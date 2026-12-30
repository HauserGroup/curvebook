//! Exponential, Growth, Radiobiology, Peak, Wave, and Standard-Curve / Polynomial equations.
//!
//! Every equation below cites the published source of its functional form in short
//! `Author (Year)` form on its model struct; the full references are collected here. Where the
//! library's parameterisation differs from the original paper (e.g. `Y0` / `Plateau` / `K` instead
//! of the original constants) the struct comment says so and names the textbook that uses the
//! library's parameterisation.
//!
//! References:
//! - Motulsky, H. J., & Christopoulos, A. (2004). *Fitting Models to Biological Data Using Linear
//!   and Nonlinear Regression: A Practical Guide to Curve Fitting*. New York: Oxford University Press.
//! - Seber, G. A. F., & Wild, C. J. (1989). *Nonlinear Regression*. New York: Wiley.
//!   (Ch. 7 growth models; ch. 8 compartmental / sum-of-exponentials models; ch. 9 multiphase and
//!   spline regressions.)
//! - Malthus, T. R. (1798). *An Essay on the Principle of Population*. London: J. Johnson.
//! - Verhulst, P.-F. (1838). Notice sur la loi que la population suit dans son accroissement.
//!   *Correspondance mathématique et physique* 10:113–121.
//! - Gompertz, B. (1825). On the nature of the function expressive of the law of human mortality,
//!   and on a new mode of determining the value of life contingencies. *Philosophical Transactions
//!   of the Royal Society of London* 115:513–583.
//! - Yin, X., Goudriaan, J., Lantinga, E. A., Vos, J., & Spiertz, H. J. (2003). A flexible sigmoid
//!   function of determinate growth. *Annals of Botany* 91:361–371. doi:10.1093/aob/mcg029.
//! - Fowler, J. F. (1989). The linear-quadratic formula and progress in fractionated radiotherapy.
//!   *British Journal of Radiology* 62(740):679–694. doi:10.1259/0007-1285-62-740-679.
//! - Chadwick, K. H., & Leenhouts, H. P. (1973). A molecular theory of cell survival. *Physics in
//!   Medicine and Biology* 18:78–87. doi:10.1088/0031-9155/18/1/007.
//! - Brenner, D. J. (2008). The linear-quadratic model is an appropriate methodology for
//!   determining isoeffective doses at large doses per fraction. *Seminars in Radiation Oncology*
//!   18:234–239. doi:10.1016/j.semradonc.2008.04.004.
//! - Hodgkin, A. L., & Huxley, A. F. (1952). A quantitative description of membrane current and its
//!   application to conduction and excitation in nerve. *Journal of Physiology* 117:500–544.
//!   doi:10.1113/jphysiol.1952.sp004764.
//! - Bevington, P. R., & Robinson, D. K. (2003). *Data Reduction and Error Analysis for the
//!   Physical Sciences*, 3rd ed. New York: McGraw-Hill. (Ch. 2: Gaussian and Lorentzian distributions.)
//! - Limpert, E., Stahel, W. A., & Abbt, M. (2001). Log-normal distributions across the sciences:
//!   keys and clues. *BioScience* 51:341–352.
//! - Weibull, W. (1951). A statistical distribution function of wide applicability. *Journal of
//!   Applied Mechanics* 18:293–297.
//! - Finney, D. J. (1971). *Probit Analysis*, 3rd ed. Cambridge: Cambridge University Press.
//! - Bloomfield, P. (2000). *Fourier Analysis of Time Series: An Introduction*, 2nd ed. New York: Wiley.
//! - Bracewell, R. N. (2000). *The Fourier Transform and Its Applications*, 3rd ed. Boston: McGraw-Hill.
//! - Draper, N. R., & Smith, H. (1998). *Applied Regression Analysis*, 3rd ed. New York: Wiley.
//! - Hudson, D. J. (1966). Fitting segmented curves whose join points have to be estimated.
//!   *Journal of the American Statistical Association* 61:1097–1129.
//! - Watts, D. G., & Bacon, D. W. (1974). Using an hyperbola as a transition model to fit
//!   two-regime straight-line data. *Technometrics* 16.
//! - Huxley, J. S. (1932). *Problems of Relative Growth*. London: Methuen.
//! - Baker, G. A., & Graves-Morris, P. (1996). *Padé Approximants*, 2nd ed. Cambridge: Cambridge
//!   University Press.

mod decay_assoc;
mod growth;
mod lines_poly;
mod peaks_gaussian;
mod waves;

use crate::library::{BuiltinEquationSpec, ModelMeta, ParametricModel, resolve_from_specs, spec_ids};
use crate::types::EquationCategory;

use decay_assoc::{
    ClassicOnePhaseAssociation, ClassicOnePhaseDecay, ClassicTwoPhaseAssociation, ClassicTwoPhaseDecay, OnePhaseAssociation, OnePhaseDecay,
    PlateauThenAssoc, PlateauThenDecay, ThreePhaseDecay, TwoPhaseAssociation, TwoPhaseDecay,
};
use growth::{
    BetaGrowthDecay, BoltzmannSigmoid, ExponentialGrowth, ExponentialPlateau, GompertzGrowth, LinearQuadraticMode, LinearQuadraticVariant,
    LogExponentialGrowth, LogisticGrowth,
};
use lines_poly::{
    CenteredPolynomial, HorizontalLine, LogLogLine, LogarithmicCurve, Pade11, Polynomial, PowerCurve, PowerSeriesTwoTerm, ProbitLine,
    SegmentalLinear, SemiLogLine, SemilogXLinYLog, SmoothHinge, StraightLine, TwoLinesIntersection,
};
use peaks_gaussian::{
    CumulativeGaussian, CumulativeGaussianCounts, CumulativeGaussianScaled, GaussianArea, GaussianCurve, LogGaussian, LognormalArea, LorentzianPeak,
    TwoGaussians, TwoLorentzians, WeibullPeak,
};
use waves::{ClassicSineWave, DampedSineWave, SincWave, SineWave};

/// Ordered single-source-of-truth registrations for the general curve equation family.
pub(crate) const CURVE_SPECS: &[BuiltinEquationSpec] = &[
    // Exponential
    BuiltinEquationSpec::new("one_phase_decay", &[], || Box::new(OnePhaseDecay)),
    BuiltinEquationSpec::new("two_phase_decay", &[], || Box::new(TwoPhaseDecay)),
    BuiltinEquationSpec::new("three_phase_decay", &[], || Box::new(ThreePhaseDecay)),
    BuiltinEquationSpec::new("plateau_followed_by_one_phase_decay", &[], || Box::new(PlateauThenDecay)),
    BuiltinEquationSpec::new("one_phase_association", &[], || Box::new(OnePhaseAssociation)),
    BuiltinEquationSpec::new("two_phase_association", &[], || Box::new(TwoPhaseAssociation)),
    BuiltinEquationSpec::new("plateau_followed_by_one_phase_association", &[], || Box::new(PlateauThenAssoc)),
    BuiltinEquationSpec::new("exponential_growth", &[], || {
        Box::new(ExponentialGrowth {
            meta: ModelMeta::new("exponential_growth", "Exponential growth", EquationCategory::Exponential, &["Y0", "k"]),
            emit_doubling_time: true,
        })
    }),
    BuiltinEquationSpec::new("log_exponential_growth", &[], || Box::new(LogExponentialGrowth)),
    // Growth
    BuiltinEquationSpec::new("exponential_plateau", &[], || Box::new(ExponentialPlateau)),
    BuiltinEquationSpec::new("logistic_growth", &[], || Box::new(LogisticGrowth)),
    BuiltinEquationSpec::new("boltzmann_sigmoid", &[], || Box::new(BoltzmannSigmoid)),
    BuiltinEquationSpec::new("gompertz_growth", &[], || Box::new(GompertzGrowth)),
    BuiltinEquationSpec::new("beta_growth_then_decay", &[], || Box::new(BetaGrowthDecay)),
    BuiltinEquationSpec::new("malthusian_growth", &["exponential_growth_malthusian"], || {
        Box::new(ExponentialGrowth {
            meta: ModelMeta::new("malthusian_growth", "Malthusian growth", EquationCategory::Growth, &["Y0", "k"]),
            emit_doubling_time: true,
        })
    }),
    // Radiobiology
    BuiltinEquationSpec::new("linear_quadratic_survival", &[], || {
        Box::new(LinearQuadraticVariant {
            meta: ModelMeta::new(
                "linear_quadratic_survival",
                "Linear-quadratic radiation survival",
                EquationCategory::Radiobiology,
                &["Alpha", "Beta"],
            ),
            mode: LinearQuadraticMode::FractionSurviving,
        })
    }),
    BuiltinEquationSpec::new("linear_quadratic_percent_surviving", &[], || {
        Box::new(LinearQuadraticVariant {
            meta: ModelMeta::new(
                "linear_quadratic_percent_surviving",
                "Linear-quadratic radiation survival (percent surviving)",
                EquationCategory::Radiobiology,
                &["Alpha", "Beta"],
            ),
            mode: LinearQuadraticMode::PercentSurviving,
        })
    }),
    BuiltinEquationSpec::new("linear_quadratic_number_surviving", &[], || {
        Box::new(LinearQuadraticVariant {
            meta: ModelMeta::new(
                "linear_quadratic_number_surviving",
                "Linear-quadratic radiation survival (number surviving)",
                EquationCategory::Radiobiology,
                &["Y0", "Alpha", "Beta"],
            ),
            mode: LinearQuadraticMode::NumberSurviving,
        })
    }),
    BuiltinEquationSpec::new("linear_quadratic_fraction_dead", &[], || {
        Box::new(LinearQuadraticVariant {
            meta: ModelMeta::new(
                "linear_quadratic_fraction_dead",
                "Linear-quadratic radiation death (fraction dead)",
                EquationCategory::Radiobiology,
                &["Alpha", "Beta"],
            ),
            mode: LinearQuadraticMode::FractionDead,
        })
    }),
    BuiltinEquationSpec::new("linear_quadratic_percent_dead", &[], || {
        Box::new(LinearQuadraticVariant {
            meta: ModelMeta::new(
                "linear_quadratic_percent_dead",
                "Linear-quadratic radiation death (percent dead)",
                EquationCategory::Radiobiology,
                &["Alpha", "Beta"],
            ),
            mode: LinearQuadraticMode::PercentDead,
        })
    }),
    BuiltinEquationSpec::new("linear_quadratic_number_dead", &[], || {
        Box::new(LinearQuadraticVariant {
            meta: ModelMeta::new(
                "linear_quadratic_number_dead",
                "Linear-quadratic radiation death (number dead)",
                EquationCategory::Radiobiology,
                &["Y0", "Alpha", "Beta"],
            ),
            mode: LinearQuadraticMode::NumberDead,
        })
    }),
    // Peak
    BuiltinEquationSpec::new("gaussian", &[], || {
        Box::new(GaussianCurve {
            meta: ModelMeta::new("gaussian", "Gaussian", EquationCategory::Gaussian, &["Amplitude", "Mean", "SD"]),
            with_baseline: false,
        })
    }),
    BuiltinEquationSpec::new("gaussian_baseline", &[], || {
        Box::new(GaussianCurve {
            meta: ModelMeta::new("gaussian_baseline", "Gaussian with baseline", EquationCategory::Gaussian, &["Baseline", "Amplitude", "Mean", "SD"]),
            with_baseline: true,
        })
    }),
    BuiltinEquationSpec::new("gaussian_area", &[], || Box::new(GaussianArea)),
    BuiltinEquationSpec::new("sum_of_two_gaussians", &[], || Box::new(TwoGaussians)),
    BuiltinEquationSpec::new("log_gaussian", &[], || Box::new(LogGaussian)),
    BuiltinEquationSpec::new("lognormal_area", &[], || Box::new(LognormalArea)),
    BuiltinEquationSpec::new("cumulative_gaussian", &[], || Box::new(CumulativeGaussian)),
    BuiltinEquationSpec::new("cumulative_gaussian_percent", &[], || Box::new(CumulativeGaussianScaled::percent())),
    BuiltinEquationSpec::new("cumulative_gaussian_fraction", &[], || Box::new(CumulativeGaussianScaled::fraction())),
    BuiltinEquationSpec::new("cumulative_gaussian_counts", &[], || Box::new(CumulativeGaussianCounts)),
    BuiltinEquationSpec::new("lorentzian", &[], || Box::new(LorentzianPeak)),
    BuiltinEquationSpec::new("sum_of_two_lorentzians", &[], || Box::new(TwoLorentzians)),
    BuiltinEquationSpec::new("weibull_peak", &[], || Box::new(WeibullPeak)),
    // Wave
    BuiltinEquationSpec::new("sine_wave", &[], || {
        Box::new(SineWave {
            meta: ModelMeta::new("sine_wave", "Sine wave", EquationCategory::SineWave, &["Amplitude", "Wavelength", "PhaseShift", "Baseline"]),
            with_baseline: true,
        })
    }),
    BuiltinEquationSpec::new("standard_sine_wave", &[], || {
        Box::new(SineWave {
            meta: ModelMeta::new(
                "standard_sine_wave",
                "Standard sine wave (zero baseline)",
                EquationCategory::SineWave,
                &["Amplitude", "Wavelength", "PhaseShift"],
            ),
            with_baseline: false,
        })
    }),
    BuiltinEquationSpec::new("damped_sine_wave", &[], || Box::new(DampedSineWave)),
    BuiltinEquationSpec::new("sinc_wave", &[], || Box::new(SincWave)),
    // Standard Curves & Polynomials
    BuiltinEquationSpec::new("horizontal_line", &[], || Box::new(HorizontalLine)),
    BuiltinEquationSpec::new("straight_line", &["polynomial_1"], || {
        Box::new(StraightLine {
            meta: ModelMeta::new("straight_line", "Straight line", EquationCategory::StandardCurve, &["Slope", "YIntercept"]),
            through_origin: false,
        })
    }),
    BuiltinEquationSpec::new("line_through_origin", &[], || {
        Box::new(StraightLine {
            meta: ModelMeta::new("line_through_origin", "Line through origin", EquationCategory::StandardCurve, &["Slope"]),
            through_origin: true,
        })
    }),
    BuiltinEquationSpec::new("pade_1_1", &[], || Box::new(Pade11)),
    BuiltinEquationSpec::new("two_lines_intersection", &[], || Box::new(TwoLinesIntersection)),
    BuiltinEquationSpec::new("segmental_linear", &[], || Box::new(SegmentalLinear)),
    BuiltinEquationSpec::new("hinge_smooth_hyperbolic", &[], || Box::new(SmoothHinge)),
    BuiltinEquationSpec::new("polynomial_2", &["quadratic"], || Box::new(Polynomial::new(2))),
    BuiltinEquationSpec::new("polynomial_3", &["cubic"], || Box::new(Polynomial::new(3))),
    BuiltinEquationSpec::new("polynomial_4", &["quartic"], || Box::new(Polynomial::new(4))),
    BuiltinEquationSpec::new("polynomial_5", &[], || Box::new(Polynomial::new(5))),
    BuiltinEquationSpec::new("polynomial_6", &[], || Box::new(Polynomial::new(6))),
    BuiltinEquationSpec::new("power_law", &["power_series"], || Box::new(PowerCurve)),
    BuiltinEquationSpec::new("power_series_two_term", &[], || Box::new(PowerSeriesTwoTerm)),
    BuiltinEquationSpec::new("logarithmic_curve", &[], || Box::new(LogarithmicCurve)),
    BuiltinEquationSpec::new("centered_poly_1", &["centered_linear", "centered_polynomial_1"], || Box::new(CenteredPolynomial::new(1))),
    BuiltinEquationSpec::new("centered_poly_2", &["centered_quadratic", "centered_polynomial_2"], || Box::new(CenteredPolynomial::new(2))),
    BuiltinEquationSpec::new("centered_poly_3", &["centered_cubic", "centered_polynomial_3"], || Box::new(CenteredPolynomial::new(3))),
    BuiltinEquationSpec::new("centered_poly_4", &["centered_quartic", "centered_polynomial_4"], || Box::new(CenteredPolynomial::new(4))),
    BuiltinEquationSpec::new("centered_poly_5", &["centered_polynomial_5"], || Box::new(CenteredPolynomial::new(5))),
    BuiltinEquationSpec::new("centered_poly_6", &["centered_polynomial_6"], || Box::new(CenteredPolynomial::new(6))),
    BuiltinEquationSpec::new("semi_log_line", &["semilog_line"], || Box::new(SemiLogLine)),
    BuiltinEquationSpec::new("semilog_x_lin_y_log", &[], || Box::new(SemilogXLinYLog)),
    BuiltinEquationSpec::new("log_log_line", &["loglog_line"], || Box::new(LogLogLine)),
    BuiltinEquationSpec::new("probit_line", &[], || Box::new(ProbitLine)),
    // Classic Legacy Reparameterizations
    BuiltinEquationSpec::new("classic_one_phase_decay", &[], || Box::new(ClassicOnePhaseDecay)),
    BuiltinEquationSpec::new("classic_two_phase_decay", &[], || Box::new(ClassicTwoPhaseDecay)),
    BuiltinEquationSpec::new("classic_one_phase_association", &[], || Box::new(ClassicOnePhaseAssociation)),
    BuiltinEquationSpec::new("classic_two_phase_association", &[], || Box::new(ClassicTwoPhaseAssociation)),
    BuiltinEquationSpec::new("classic_exponential_growth", &[], || {
        Box::new(ExponentialGrowth {
            meta: ModelMeta::new("classic_exponential_growth", "Exponential growth (classic)", EquationCategory::Exponential, &["Start", "K"]),
            emit_doubling_time: true,
        })
    }),
    BuiltinEquationSpec::new("classic_sine_wave", &[], || Box::new(ClassicSineWave)),
];

const CURVE_EQUATION_ID_ARRAY: [&str; CURVE_SPECS.len()] = spec_ids::<{ CURVE_SPECS.len() }>(CURVE_SPECS);

/// Canonical IDs exposed by the general curve equation catalog.
pub const CURVE_EQUATION_IDS: &[&str] = &CURVE_EQUATION_ID_ARRAY;

/// Resolve any non-pharmacology, non-NIST built-in equation ID into a [`ParametricModel`].
#[must_use]
pub fn resolve_curve_model(norm_id: &str) -> Option<Box<dyn ParametricModel>> {
    resolve_from_specs(CURVE_SPECS, norm_id)
}

pub(super) fn estimate_ols_from_pairs(pairs: &[(f64, f64)]) -> (f64, f64) {
    if pairs.is_empty() {
        return (1.0, 0.0);
    }
    let ys: Vec<f64> = pairs.iter().map(|&(_, y)| y).collect();
    if curvebook_math::varies_only_by_rounding(&ys) {
        return (0.0, pairs.first().map_or(0.0, |&(_, y)| y));
    }
    let n = pairs.len() as f64;
    let mut sx = curvebook_math::sum::NeumaierSum::new();
    let mut sy = curvebook_math::sum::NeumaierSum::new();
    for &(x, y) in pairs {
        sx.add(x);
        sy.add(y);
    }
    let mean_x = sx.total() / n;
    let mean_y = sy.total() / n;
    let mut max_dx = 0.0_f64;
    let mut max_x = 0.0_f64;
    for &(x, _) in pairs {
        max_dx = max_dx.max((x - mean_x).abs());
        max_x = max_x.max(x.abs());
    }
    if !max_dx.is_finite() || max_dx <= 16.0 * f64::EPSILON * max_x {
        return (0.0, mean_y);
    }
    let mut sxx_s = curvebook_math::sum::NeumaierSum::new();
    let mut sxy_s = curvebook_math::sum::NeumaierSum::new();
    for &(x, y) in pairs {
        let u = (x - mean_x) / max_dx;
        sxx_s.add(u * u);
        sxy_s.add(u * (y - mean_y));
    }
    let denom = sxx_s.total();
    let slope = if denom > 0.0 && denom.is_finite() {
        let s = (sxy_s.total() / denom) / max_dx;
        if s.is_finite() { s } else { 0.0 }
    } else {
        0.0
    };
    let intercept = mean_y - slope * mean_x;
    (slope, if intercept.is_finite() { intercept } else { mean_y })
}

#[cfg(test)]
mod tests {
    use super::estimate_ols_from_pairs;
    use crate::library::get_builtin_model;
    use crate::types::DataPoint;

    #[test]
    fn initial_guesses_snap_rounding_dust_and_guard_intercept_overflow() {
        let ulp_pairs = [(1.0, 0.3), (2.0, 0.1 + 0.2), (3.0, 0.3), (4.0, 0.1 + 0.2)];
        assert_eq!(estimate_ols_from_pairs(&ulp_pairs), (0.0, 0.3));

        let line = get_builtin_model("straight_line").unwrap();
        let huge_pts = [DataPoint::xy(1e300, 1.0), DataPoint::xy(1e300 + 1e290, 1e200)];
        let g = line.initial_guess(&huge_pts);
        assert!(g.iter().all(|v| v.is_finite()), "straight_line guess overflowed: {g:?}");

        let ulp_pts: Vec<DataPoint> = (1..=6).map(|i| DataPoint::xy(f64::from(i), if i % 2 == 0 { 0.3 } else { 0.1 + 0.2 })).collect();
        for id in [
            "4pl",
            "agonist_vs_response_4pl",
            "log_agonist_vs_response_5pl",
            "bell_shaped_dose_response",
            "biphasic_dose_response",
            "log_agonist_vs_response_ecf",
            "absolute_ic50_4pl",
        ] {
            let model = get_builtin_model(id).unwrap();
            let guess = model.initial_guess(&ulp_pts);
            assert!(guess.iter().all(|v| v.is_finite()), "{id}: {guess:?}");
            let (bottom, top) = if id == "bell_shaped_dose_response" { (guess[0], guess[2]) } else { (guess[0], guess[1]) };
            assert_eq!(bottom, top, "{id}: expected snapped constant asymptotes, got {guess:?}");
        }
    }
}
