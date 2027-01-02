//! Nonlinear regression fitting, weighting, model-comparison, and outlier term definitions
//! (`DP5`, `I5.10`, `R36.7`).

use curvebook_doc::{FitMethod, ModelComparisonMethod, WeightingScheme};

use crate::ManualTopic;
use crate::egui_shell::ui_kit::TermDefinitionSpec;
use crate::i18n::tr;

/// Localized term definition + citation context for nonlinear model comparison methods.
#[must_use]
pub(in crate::egui_shell) fn fit_compare_definition(locale: &str, method: ModelComparisonMethod) -> TermDefinitionSpec<'static> {
    let spec = match method {
        ModelComparisonMethod::ExtraSumOfSquaresF => TermDefinitionSpec::new("Extra sum-of-squares F-test", tr(locale, "term_def.fit.compare.extra_f"))
            .with_reference_detail("Motulsky & Christopoulos (2004): F = [(SS₁ − SS₂)/(DF₁ − DF₂)] / (SS₂/DF₂) for nested Gaussian least-squares models."),
        ModelComparisonMethod::Aicc => TermDefinitionSpec::new("AICc", tr(locale, "term_def.fit.compare.aicc"))
            .with_reference_detail("Hurvich & Tsai (1989); Burnham & Anderson (2002): Small-sample corrected Akaike Information Criterion with Akaike weights and evidence ratio."),
        ModelComparisonMethod::LikelihoodRatioTest => TermDefinitionSpec::new("Likelihood Ratio Test (LRT)", tr(locale, "term_def.fit.compare.lrt"))
            .with_reference_detail("Wilks (1938): Asymptotic chi-square deviance difference G² = 2·(ℓ_full − ℓ_null) ~ χ²(Δk) for nested likelihood or Poisson models."),
    };
    spec.with_manual_url(ManualTopic::FittingModelComparison.url())
}

/// Localized term definition + citation context for nonlinear regression objectives.
#[must_use]
pub(in crate::egui_shell) fn fit_method_definition(locale: &str, method: FitMethod) -> TermDefinitionSpec<'static> {
    let spec = match method {
        FitMethod::LeastSquares => TermDefinitionSpec::new("Ordinary / Weighted Least Squares", tr(locale, "term_def.fit.method.ls"))
            .with_reference_detail("Levenberg–Marquardt (1963) Gauss–Newton minimization of weighted squared residuals Σ w_i·(y_i − ŷ_i)² under Gaussian error."),
        FitMethod::PoissonDeviance => TermDefinitionSpec::new("Poisson Count Regression (Deviance)", tr(locale, "term_def.fit.method.poisson"))
            .with_reference_detail("McCullagh & Nelder (1989): Minimizes Poisson log-likelihood deviance 2·Σ[y_i·ln(y_i/ŷ_i) − (y_i − ŷ_i)] for non-negative count data."),
        FitMethod::RobustCauchy => TermDefinitionSpec::new("Cauchy M-estimator (Robust Regression)", tr(locale, "term_def.fit.method.robust"))
            .with_reference_detail("Motulsky & Brown (2006): Minimizes Lorentzian/Cauchy loss Σ ln(1 + (r_i / s)²) so extreme residuals cannot pull the fitted curve."),
        FitMethod::RoutOutlierElimination { .. } => TermDefinitionSpec::new("ROUT (Q)", tr(locale, "term_def.fit.method.rout"))
            .with_reference_detail("Motulsky & Brown (2006): Fits robust Cauchy model, computes RSDR scale, flags outliers via Benjamini–Hochberg FDR at Q%, and refits cleaned points."),
    };
    spec.with_manual_url(ManualTopic::FittingMethods.url())
}

/// Localized term definition + citation context for nonlinear residual weighting schemes.
#[must_use]
pub(in crate::egui_shell) fn fit_weighting_definition(locale: &str, scheme: WeightingScheme) -> TermDefinitionSpec<'static> {
    let spec = match scheme {
        WeightingScheme::None => TermDefinitionSpec::new("No weighting", tr(locale, "term_def.fit.weight.none"))
            .with_reference_detail("Homoscedastic unweighted least squares (w_i = 1), optimal when residual SD is constant across all Y magnitudes."),
        WeightingScheme::RelativeSquare => TermDefinitionSpec::new("Relative 1/Y\u{00b2}", tr(locale, "term_def.fit.weight.rel_sq"))
            .with_reference_detail("Minimizes squared relative residuals Σ ((y_i − ŷ_i) / Y_i)²; optimal when measurement SD scales proportionally with Y (constant %CV)."),
        WeightingScheme::Relative => TermDefinitionSpec::new("Poisson-like 1/|Y|", tr(locale, "term_def.fit.weight.rel"))
            .with_reference_detail("Weighted least squares with w_i = 1 / |Y_i|; appropriate when variance grows linearly with the signal magnitude (Poisson-like scatter)."),
        WeightingScheme::InverseX => TermDefinitionSpec::new("1/X", tr(locale, "term_def.fit.weight.inv_x"))
            .with_reference_detail("Calibration-curve weighting w_i = 1 / |X_i| giving moderate priority to low-concentration standards."),
        WeightingScheme::InverseX2 => TermDefinitionSpec::new("1/X\u{00b2}", tr(locale, "term_def.fit.weight.inv_x2"))
            .with_reference_detail("Calibration-curve weighting w_i = 1 / X_i² emphasizing accuracy at low concentrations where assay SD scales with X."),
        WeightingScheme::ObservedSd => TermDefinitionSpec::new("1/SD\u{00b2} of replicates", tr(locale, "term_def.fit.weight.obs_sd"))
            .with_reference_detail("Inverse-variance weighting w_i = 1 / SD_i² giving higher weight to rows with tighter replicate precision."),
        WeightingScheme::GeneralPowerY(_) => TermDefinitionSpec::new("General power 1/|Y|^k", tr(locale, "term_def.fit.weight.gen_power_y"))
            .with_reference_detail("Power-of-Y variance weighting w_i = 1 / |Y_i|^k accommodating heteroscedastic assay variance."),
    };
    spec.with_manual_url(ManualTopic::FittingWeighting.url())
}

/// Localized term definition + citation context for standalone Outlier Detection algorithms.
#[must_use]
pub(in crate::egui_shell) fn outlier_method_definition(locale: &str, is_rout: bool) -> TermDefinitionSpec<'static> {
    let spec = if is_rout {
        TermDefinitionSpec::new("ROUT (Q)", tr(locale, "term_def.outlier.rout"))
            .with_reference_detail("Motulsky & Brown (2006): Robust median/RSDR scale estimation with Benjamini–Hochberg FDR at Q%; reliably flags multiple simultaneous outliers without masking.")
    } else {
        TermDefinitionSpec::new("Grubbs' ESD test", tr(locale, "term_def.outlier.grubbs"))
            .with_reference_detail("Grubbs (1969); Rosner (1983): Extreme Studentized Deviate Z = max|x_i − x̄| / s under Gaussianity; designed for a single outlier (or iterative ESD).")
    };
    spec.with_manual_url(ManualTopic::OutlierDetection.url())
}
