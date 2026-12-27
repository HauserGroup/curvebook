//! Canonical built-in equation DSL templates and plain/LaTeX display formulas.
//!
//! Single source of truth for both the equation library DSL cloning path and methods-report
//! equation descriptions. Functional forms follow:
//! - Motulsky, H. J., & Christopoulos, A. (2004). *Fitting Models to Biological Data Using Linear
//!   and Nonlinear Regression: A Practical Guide to Curve Fitting*. New York: Oxford University Press.
//! - NIST Statistical Reference Datasets, Nonlinear Regression:
//!   <https://www.itl.nist.gov/div898/strd/nls/nls_main.shtml>.

use super::{BuiltinEquationFormula, canonical_builtin_equation_id};

struct StaticFormulaRow {
    ids: &'static [&'static str],
    dsl_body: &'static str,
    dsl_transforms: Option<&'static str>,
    display_plain: Option<&'static str>,
    display_tex: Option<&'static str>,
}

const fn row(ids: &'static [&'static str], dsl_body: &'static str) -> StaticFormulaRow {
    StaticFormulaRow { ids, dsl_body, dsl_transforms: None, display_plain: None, display_tex: None }
}

const fn row_tex(ids: &'static [&'static str], dsl_body: &'static str, display_tex: &'static str) -> StaticFormulaRow {
    StaticFormulaRow { ids, dsl_body, dsl_transforms: None, display_plain: None, display_tex: Some(display_tex) }
}

const fn row_full(
    ids: &'static [&'static str],
    dsl_body: &'static str,
    dsl_transforms: Option<&'static str>,
    display_plain: Option<&'static str>,
    display_tex: Option<&'static str>,
) -> StaticFormulaRow {
    StaticFormulaRow { ids, dsl_body, dsl_transforms, display_plain, display_tex }
}

static STATIC_FORMULAS: &[StaticFormulaRow] = &[
    // --- Dose-response & pharmacology ---
    row_full(
        &["log_agonist_vs_response_3pl", "classic_sigmoidal_dose_response"],
        "Y = Bottom + (Top - Bottom) / (1 + 10^(LogEC50 - X))",
        Some("EC50 = 10^LogEC50\nSpan = Top - Bottom"),
        None,
        Some("Y = \\mathrm{Bottom} + \\frac{\\mathrm{Top} - \\mathrm{Bottom}}{1 + 10^{\\mathrm{LogEC50} - X}}"),
    ),
    row_full(
        &["log_agonist_vs_response_4pl", "classic_sigmoidal_dose_response_variable_slope"],
        "Y = Bottom + (Top - Bottom) / (1 + 10^((LogEC50 - X) * HillSlope))",
        Some("EC50 = 10^LogEC50\nSpan = Top - Bottom"),
        None,
        Some("Y = \\mathrm{Bottom} + \\frac{\\mathrm{Top} - \\mathrm{Bottom}}{1 + 10^{(\\mathrm{LogEC50} - X)\\cdot \\mathrm{HillSlope}}}"),
    ),
    row_tex(&["log_agonist_vs_response_normalized"], "Y = 100 / (1 + 10^(LogEC50 - X))", "Y = \\frac{100}{1 + 10^{\\mathrm{LogEC50} - X}}"),
    row_tex(
        &["log_agonist_vs_response_normalized_var"],
        "Y = 100 / (1 + 10^((LogEC50 - X) * HillSlope))",
        "Y = \\frac{100}{1 + 10^{(\\mathrm{LogEC50} - X)\\cdot \\mathrm{HillSlope}}}",
    ),
    row_tex(
        &["agonist_vs_response_3pl"],
        "Y = Bottom + (Top - Bottom) * X / (EC50 + X)",
        "Y = \\mathrm{Bottom} + \\frac{(\\mathrm{Top} - \\mathrm{Bottom}) X}{\\mathrm{EC50} + X}",
    ),
    row_tex(
        &["agonist_vs_response_4pl"],
        "Y = Bottom + (Top - Bottom) * X^HillSlope / (EC50^HillSlope + X^HillSlope)",
        "Y = \\mathrm{Bottom} + \\frac{(\\mathrm{Top} - \\mathrm{Bottom}) X^{\\mathrm{HillSlope}}}{\\mathrm{EC50}^{\\mathrm{HillSlope}} + X^{\\mathrm{HillSlope}}}",
    ),
    row(&["agonist_vs_response_normalized"], "Y = 100 * X / (EC50 + X)"),
    row(&["agonist_vs_response_normalized_var"], "Y = 100 * X^HillSlope / (EC50^HillSlope + X^HillSlope)"),
    row(&["log_agonist_vs_response_5pl"], "Y = Bottom + (Top - Bottom) / (1 + (2^(1 / S) - 1) * 10^((LogEC50 - X) * HillSlope))^S"),
    row(&["agonist_vs_response_5pl"], "Y = Bottom + (Top - Bottom) / (1 + (2^(1 / S) - 1) * (X / EC50)^(-HillSlope))^S"),
    row(
        &["bell_shaped_dose_response"],
        "Y = Dip + (Plateau1 - Dip) / (1 + 10^((X - LogEC50_1) * nH1)) + (Plateau2 - Dip) / (1 + 10^((LogEC50_2 - X) * nH2))",
    ),
    row(&["bell_shaped_dose_response_conc"], "Y = Dip + (Plateau1 - Dip) / (1 + (X / EC50_1)^nH1) + (Plateau2 - Dip) / (1 + (X / EC50_2)^(-nH2))"),
    row(
        &["biphasic_dose_response"],
        "Y = Bottom + (Top - Bottom) * (Frac / (1 + 10^((LogEC50_1 - X) * nH1)) + (1 - Frac) / (1 + 10^((LogEC50_2 - X) * nH2)))",
    ),
    row(
        &["biphasic_dose_response_conc"],
        "Y = Bottom + (Top - Bottom) * (Frac / (1 + (X / EC50_1)^(-nH1)) + (1 - Frac) / (1 + (X / EC50_2)^(-nH2)))",
    ),
    row(&["log_agonist_vs_response_ecf"], "Y = Bottom + (Top - Bottom) / (1 + ((100 - F) / F) * 10^((LogECF - X) * HillSlope))"),
    row(&["agonist_vs_response_ecf"], "Y = Bottom + (Top - Bottom) / (1 + ((100 - F) / F) * (X / ECF)^(-HillSlope))"),
    row(
        &["ec50_shift_gaddum_schild"],
        "LogEC50Shift = LogEC50 + log10(1 + (AntagConc * 10^pA2)^SchildSlope)\nY = Bottom + (Top - Bottom) / (1 + 10^((LogEC50Shift - X) * HillSlope))",
    ),
    row(
        &["ec50_shift_gaddum_schild_conc"],
        "EC50Shift = EC50 * (1 + (AntagConc * 10^pA2)^SchildSlope)\nY = Bottom + (Top - Bottom) / (1 + (X / EC50Shift)^(-HillSlope))",
    ),
    row(
        &["ec50_shift_gaddum_schild_unity_log"],
        "LogEC50Shift = LogEC50 + log10(1 + AntagConc * 10^pKB)\nY = Bottom + (Top - Bottom) / (1 + 10^((LogEC50Shift - X) * HillSlope))",
    ),
    row(
        &["ec50_shift_gaddum_schild_unity_conc"],
        "EC50Shift = EC50 * (1 + AntagConc * 10^pKB)\nY = Bottom + (Top - Bottom) / (1 + (X / EC50Shift)^(-HillSlope))",
    ),
    row(
        &["ec50_shift_ratio_log"],
        "<A> Y = Bottom + (Top - Bottom) / (1 + 10^((LogEC50Control - X) * HillSlope))\n<~A> LogEC50Shift = LogEC50Control + log10(EC50Ratio)\n<~A> Y = Bottom + (Top - Bottom) / (1 + 10^((LogEC50Shift - X) * HillSlope))",
    ),
    row(
        &["ec50_shift_ratio_conc"],
        "<A> Y = Bottom + (Top - Bottom) / (1 + (X / EC50Control)^(-HillSlope))\n<~A> Y = Bottom + (Top - Bottom) / (1 + (X / (EC50Control * EC50Ratio))^(-HillSlope))",
    ),
    row(
        &["allosteric_ec50_shift"],
        "Ratio = (1 + ModConc / 10^LogKB) / (1 + 10^Logalpha * ModConc / 10^LogKB)\nY = Bottom + (Top - Bottom) / (1 + 10^((LogEC50 + log10(Ratio) - X) * HillSlope))",
    ),
    row(
        &["allosteric_ec50_shift_conc"],
        "Ratio = (1 + ModConc / Kb) / (1 + alpha * ModConc / Kb)\nY = Bottom + (Top - Bottom) / (1 + (X / (EC50 * Ratio))^(-HillSlope))",
    ),
    row(
        &["operational_model_agonist"],
        "<A> Y = Basal + (EffectMax - Basal) / (1 + 10^((LogEC50 - X) * n))\n<~A> Y = Basal + (EffectMax - Basal) / (1 + ((10^LogKA + 10^X) / 10^(LogTau + X))^n)",
    ),
    row(
        &["operational_model_agonist_conc"],
        "<A> Y = Basal + (EffectMax - Basal) * X^n / (EC50^n + X^n)\n<~A> Y = Basal + (EffectMax - Basal) * (Tau * X)^n / ((Tau * X)^n + (KA + X)^n)",
    ),
    row(
        &["operational_model_depletion_log"],
        "A = 10^X\nKA = 10^LogKA\nTau = 10^LogTau\nY = Basal + (EffectMax - Basal) / (1 + ((KA + A) / (Tau * A))^n)",
    ),
    row(&["operational_model_depletion_conc"], "Y = Basal + (EffectMax - Basal) * (Tau * X)^n / ((Tau * X)^n + (KA + X)^n)"),
    row_full(
        &["log_inhibitor_vs_response_3pl", "one_site_fit_logic50"],
        "Y = Bottom + (Top - Bottom) / (1 + 10^(X - LogIC50))",
        Some("IC50 = 10^LogIC50\nSpan = Top - Bottom"),
        None,
        Some("Y = \\mathrm{Bottom} + \\frac{\\mathrm{Top} - \\mathrm{Bottom}}{1 + 10^{X - \\mathrm{LogIC50}}}"),
    ),
    row_full(
        &["log_inhibitor_vs_response_4pl"],
        "Y = Bottom + (Top - Bottom) / (1 + 10^((X - LogIC50) * HillSlope))",
        Some("IC50 = 10^LogIC50\nSpan = Top - Bottom"),
        None,
        Some("Y = \\mathrm{Bottom} + \\frac{\\mathrm{Top} - \\mathrm{Bottom}}{1 + 10^{(X - \\mathrm{LogIC50})\\cdot \\mathrm{HillSlope}}}"),
    ),
    row_tex(&["log_inhibitor_vs_response_normalized"], "Y = 100 / (1 + 10^(X - LogIC50))", "Y = \\frac{100}{1 + 10^{X - \\mathrm{LogIC50}}}"),
    row_tex(
        &["log_inhibitor_vs_response_normalized_var"],
        "Y = 100 / (1 + 10^((X - LogIC50) * HillSlope))",
        "Y = \\frac{100}{1 + 10^{(X - \\mathrm{LogIC50})\\cdot \\mathrm{HillSlope}}}",
    ),
    row_tex(
        &["inhibitor_vs_response_3pl"],
        "Y = Bottom + (Top - Bottom) / (1 + X / IC50)",
        "Y = \\mathrm{Bottom} + \\frac{\\mathrm{Top} - \\mathrm{Bottom}}{1 + X / \\mathrm{IC50}}",
    ),
    row_tex(
        &["inhibitor_vs_response_4pl"],
        "Y = Bottom + (Top - Bottom) / (1 + (X / IC50)^HillSlope)",
        "Y = \\mathrm{Bottom} + \\frac{\\mathrm{Top} - \\mathrm{Bottom}}{1 + (X / \\mathrm{IC50})^{\\mathrm{HillSlope}}}",
    ),
    row(&["inhibitor_vs_response_normalized"], "Y = 100 / (1 + X / IC50)"),
    row(&["inhibitor_vs_response_normalized_var"], "Y = 100 / (1 + (X / IC50)^(-HillSlope))"),
    row(
        &["absolute_ic50_4pl"],
        "Mid = 0.5 * (Control0 + Control100)\nY = Bottom + (Top - Bottom) / (1 + ((Top - Mid) / (Mid - Bottom)) * 10^((X - LogIC50) * HillSlope))",
    ),
    row(
        &["absolute_ic50_4pl_conc"],
        "Mid = 0.5 * (Control0 + Control100)\nY = Bottom + (Top - Bottom) / (1 + ((Top - Mid) / (Mid - Bottom)) * (X / IC50)^HillSlope)",
    ),
    // --- Receptor binding & enzyme kinetics ---
    row_tex(&["one_site_specific_binding", "classic_one_site_binding"], "Y = Bmax * X / (Kd + X)", "Y = \\frac{B_{\\max} X}{K_d + X}"),
    row(&["classic_two_site_binding"], "Y = Bmax1 * X / (Kd1 + X) + Bmax2 * X / (Kd2 + X)"),
    row(&["classic_one_site_competition"], "Y = Bottom + (Top - Bottom) / (1 + 10^(X - LogEC50))"),
    row(
        &["classic_two_site_competition"],
        "Y = Bottom + (Top - Bottom) * (Fraction_1 / (1 + 10^(X - LogEC50_1)) + (1 - Fraction_1) / (1 + 10^(X - LogEC50_2)))",
    ),
    row_tex(&["one_site_specific_hill"], "Y = Bmax * X^h / (Kd^h + X^h)", "Y = \\frac{B_{\\max} X^h}{K_d^h + X^h}"),
    row(&["one_site_total_and_ns"], "Y = Bmax * X / (Kd + X) + NS * X + Background"),
    row(&["one_site_total_and_ns_global"], "<A> Y = Bmax * X / (Kd + X) + NS * X + Background\n<~A> Y = NS * X + Background"),
    row(
        &["two_site_total_and_ns_global"],
        "<A> Y = BmaxHi * X / (KdHi + X) + BmaxLo * X / (KdLo + X) + NS * X + Background\n<~A> Y = NS * X + Background",
    ),
    row(&["one_site_specific_ligand_depletion"], "KdEff = Kd * (1 + NS)\nY = 0.5 * (Rt + X + KdEff - sqrt((KdEff + Rt - X)^2 + 4 * KdEff * X))"),
    row(
        &["one_site_total_ligand_depletion"],
        "KdCpm = Kd * Vol * 1000 * SpecAct\nB = KdCpm * (1 + NS) + X * (1 + 2 * NS) + Bmax\nC = X * (NS * KdCpm + NS * X + Bmax)\nY = (2 * C) / (B + sqrt(B^2 - 4 * (1 + NS) * C))",
    ),
    row(
        &["one_site_competition_ligand_depletion"],
        "KdEff = KdNM * (1 + NS)\nR = KdNM * (Y * (1 + NS) - NS * HotNM) / (HotNM - Y)\nI_nM = 10^(X + 9)\nKi_nM = 10^(LogKi + 9)\nR + R * HotNM / (KdEff + R) + R * I_nM / (Ki_nM + R) = Rt",
    ),
    row(
        &["allosteric_modulator_saturation"],
        "Num = Bmax * X * (1 + alpha * ModConc / Kb)\nDen = Kd * (1 + ModConc / Kb) + X * (1 + alpha * ModConc / Kb)\nY = Num / Den",
    ),
    row(
        &["allosteric_modulator_competition"],
        "Factor = (1 + 10^(X - LogKB)) / (1 + 10^(X - LogKB + LogAlpha))\nY = Y0 * (RadioligandNM + HotKdNM) / (RadioligandNM + HotKdNM * Factor)",
    ),
    row(&["homologous_one_site_competition"], "Y = Bmax * HotConc / (HotConc + 10^X + Kd) + NS"),
    row(&["two_sites_specific_binding"], "Y = BmaxHi * X / (KdHi + X) + BmaxLo * X / (KdLo + X)"),
    row(&["one_site_fit_ki"], "LogIC50 = LogKi + log10(1 + HotConc_nM / HotKd_nM)\nY = Bottom + (Top - Bottom) / (1 + 10^(X - LogIC50))"),
    row(
        &["two_sites_fit_logic50"],
        "Y = Bottom + (Top - Bottom) * (FractionHi / (1 + 10^(X - LogIC50_Hi)) + (1 - FractionHi) / (1 + 10^(X - LogIC50_Lo)))",
    ),
    row(
        &["two_sites_fit_ki"],
        "LogIC50Hi = LogKiHi + log10(1 + HotNM / HotKdNMHi)\nLogIC50Lo = LogKiLo + log10(1 + HotNM / HotKdNMLo)\nY = Bottom + (Top - Bottom) * (FractionHi / (1 + 10^(X - LogIC50Hi)) + (1 - FractionHi) / (1 + 10^(X - LogIC50Lo)))",
    ),
    row(&["dissociation_one_phase"], "Y = (Y0 - NS) * exp(-Koff * X) + NS"),
    row(&["association_kinetics_one_conc"], "Lig = Hotnm * 1e-9\nKob = Kon * Lig + Koff\nY = (Bmax * Kon * Lig / Kob) * (1 - exp(-Kob * X))"),
    row(&["association_kinetics_two_conc"], "Kob = Kon * LigandConc + Koff\nY = (Bmax * Kon * LigandConc / Kob) * (1 - exp(-Kob * X))"),
    row(
        &["assoc_then_dissoc"],
        "Kob = Kon * LigandConc + Koff\nEq = Bmax * Kon * LigandConc / Kob\nY = Eq * (1 - exp(-Kob * min(X, Time0))) * exp(-Koff * max(0, X - Time0))",
    ),
    row(
        &["motulsky_mahan_kinetics"],
        "KA = kon1 * L + koff1\nKB = kon2 * I + koff2\nS = sqrt((KA - KB)^2 + 4 * kon1 * kon2 * L * I)\nKF = 0.5 * (KA + KB + S)\nKS = 0.5 * (KA + KB - S)\nY = (Bmax * kon1 * L / (KF - KS)) * (koff2 * (KF - KS) / (KF * KS) + (koff2 - KF) / KF * exp(-KF * X) - (koff2 - KS) / KS * exp(-KS * X))",
    ),
    row_tex(&["michaelis_menten"], "Y = Vmax * X / (Km + X)", "Y = \\frac{V_{\\max} X}{K_m + X}"),
    row(&["kcat_enzyme_kinetics"], "Y = Et * kcat * X / (Km + X)"),
    row(&["allosteric_sigmoidal_kinetics"], "Y = Vmax * X^h / (Khalf^h + X^h)"),
    row(&["substrate_inhibition"], "Y = Vmax * X / (Km + X * (1 + X / Ki))"),
    row(&["competitive_inhibition"], "Y = Vmax * X / (Km * (1 + I / Ki) + X)"),
    row(&["noncompetitive_inhibition"], "Y = Vmax * X / ((1 + I / Ki) * (Km + X))"),
    row(&["uncompetitive_inhibition"], "Y = Vmax * X / (Km + X * (1 + I / alphaKi))"),
    row(&["mixed_model_inhibition"], "Y = Vmax * X / (Km * (1 + I / Ki) + X * (1 + I / (Alpha * Ki)))"),
    row(&["morrison_tight_binding_ki"], "KiApp = Ki * (1 + S / Km)\nB = Et + X + KiApp\nY = Vo * (1 - (B - sqrt(B^2 - 4 * Et * X)) / (2 * Et))"),
    // --- Exponential, growth, peaks, waves, standard curves ---
    row_full(
        &["one_phase_decay"],
        "Y = (Y0 - Plateau) * exp(-K * X) + Plateau",
        Some("HalfLife = ln(2) / K\nTau = 1 / K\nSpan = Y0 - Plateau"),
        None,
        Some("Y = (Y_0 - \\mathrm{Plateau}) e^{-K X} + \\mathrm{Plateau}"),
    ),
    row_full(
        &["two_phase_decay"],
        "SpanFast = (Y0 - Plateau) * PercentFast / 100\nSpanSlow = (Y0 - Plateau) * (100 - PercentFast) / 100\nY = Plateau + SpanFast * exp(-KFast * X) + SpanSlow * exp(-KSlow * X)",
        Some("HalfLifeFast = ln(2) / KFast\nHalfLifeSlow = ln(2) / KSlow\nSpan = Y0 - Plateau"),
        Some("Y = Plateau + (Y0 - Plateau) * ((PercentFast / 100) * exp(-KFast * X) + (1 - PercentFast / 100) * exp(-KSlow * X))"),
        Some(
            "Y = \\mathrm{Plateau} + (Y_0 - \\mathrm{Plateau})\\left(\\frac{\\%\\mathrm{Fast}}{100}e^{-K_{\\mathrm{fast}}X} + \\left(1 - \\frac{\\%\\mathrm{Fast}}{100}\\right)e^{-K_{\\mathrm{slow}}X}\\right)",
        ),
    ),
    row(
        &["three_phase_decay"],
        "Span = Y0 - Plateau\nY = Plateau + Span * ((PercentFast / 100) * exp(-KFast * X) + (PercentSlow / 100) * exp(-KSlow * X) + (1 - (PercentFast + PercentSlow) / 100) * exp(-KVerySlow * X))",
    ),
    row(&["plateau_followed_by_one_phase_decay"], "Y = (Y0 - Plateau) * exp(-K * max(0, X - X0)) + Plateau"),
    row_full(
        &["one_phase_association"],
        "Y = Y0 + (Plateau - Y0) * (1 - exp(-K * X))",
        Some("HalfTime = ln(2) / K\nTau = 1 / K\nSpan = Plateau - Y0"),
        None,
        Some("Y = Y_0 + (\\mathrm{Plateau} - Y_0)(1 - e^{-K X})"),
    ),
    row(
        &["two_phase_association"],
        "Span = Plateau - Y0\nY = Y0 + Span * ((PercentFast / 100) * (1 - exp(-KFast * X)) + (1 - PercentFast / 100) * (1 - exp(-KSlow * X)))",
    ),
    row(&["plateau_followed_by_one_phase_association"], "Y = Y0 + (Plateau - Y0) * (1 - exp(-K * max(0, X - X0)))"),
    row_full(&["exponential_growth", "malthusian_growth"], "Y = Y0 * exp(k * X)", Some("DoublingTime = ln(2) / k"), None, Some("Y = Y_0 e^{k X}")),
    row(&["log_exponential_growth"], "Y = LnY0 + k * X"),
    row_tex(&["exponential_plateau"], "Y = YM - (YM - Y0) * exp(-k * X)", "Y = Y_M - (Y_M - Y_0) e^{-k X}"),
    row_full(
        &["logistic_growth"],
        "Y = YM * Y0 / ((YM - Y0) * exp(-k * X) + Y0)",
        None,
        Some("Y = YM * Y0 / (Y0 + (YM - Y0) * exp(-k * X))"),
        Some("Y = \\frac{Y_M Y_0}{Y_0 + (Y_M - Y_0) e^{-k X}}"),
    ),
    row(&["boltzmann_sigmoid"], "Y = Bottom + (Top - Bottom) / (1 + exp((V50 - X) / Slope))"),
    row_full(
        &["gompertz_growth"],
        "Y = YM * (Y0 / YM)^(exp(-k * X))",
        None,
        Some("Y = YM * (Y0 / YM)^exp(-k * X)"),
        Some("Y = Y_M (Y_0 / Y_M)^{e^{-k X}}"),
    ),
    row(&["beta_growth_then_decay"], "Y = IF(X <= 0, 0, IF(X <= te, Ym * (1 + (te - X) / (te - tm)) * (X / te)^(te / (te - tm)), Ym))"),
    row(&["linear_quadratic_survival"], "Y = exp(-(Alpha * X + Beta * X^2))"),
    row(&["linear_quadratic_percent_surviving"], "Y = 100 * exp(-(Alpha * X + Beta * X^2))"),
    row(&["linear_quadratic_number_surviving"], "Y = Y0 * exp(-(Alpha * X + Beta * X^2))"),
    row(&["linear_quadratic_fraction_dead"], "Y = 1 - exp(-(Alpha * X + Beta * X^2))"),
    row(&["linear_quadratic_percent_dead"], "Y = 100 * (1 - exp(-(Alpha * X + Beta * X^2)))"),
    row(&["linear_quadratic_number_dead"], "Y = Y0 * (1 - exp(-(Alpha * X + Beta * X^2)))"),
    row_tex(
        &["gaussian"],
        "Y = Amplitude * exp(-0.5 * ((X - Mean) / SD)^2)",
        "Y = \\mathrm{Amplitude} \\cdot \\exp\\!\\left(-\\frac{(X - \\mu)^2}{2\\sigma^2}\\right)",
    ),
    row(&["gaussian_baseline"], "Y = Baseline + Amplitude * exp(-0.5 * ((X - Mean) / SD)^2)"),
    row(&["gaussian_area"], "Y = (Area / (SD * sqrt(2 * PI))) * exp(-0.5 * ((X - Mean) / SD)^2)"),
    row(&["sum_of_two_gaussians"], "Y = Amp1 * exp(-0.5 * ((X - Mean1) / SD1)^2) + Amp2 * exp(-0.5 * ((X - Mean2) / SD2)^2)"),
    row(&["log_gaussian"], "Y = Amplitude * exp(-0.5 * (ln(X / GeoMean) / ln(GeoSD))^2)"),
    row(&["lognormal_area"], "Y = (A / X) * exp(-0.5 * (ln(X / GeoMean) / ln(GeoSD))^2)"),
    row(&["cumulative_gaussian"], "Y = Bottom + (Top - Bottom) * 0.5 * (1 + erf((X - Mean) / (SD * SQRT2)))"),
    row(&["cumulative_gaussian_percent"], "Y = 100 * normcdf((X - Mean) / SD)"),
    row(&["cumulative_gaussian_fraction"], "Y = normcdf((X - Mean) / SD)"),
    row(&["cumulative_gaussian_counts"], "Y = N * normcdf((X - Mean) / SD)"),
    row(&["lorentzian"], "Y = Amplitude / (1 + ((X - Center) / Width)^2)"),
    row(&["sum_of_two_lorentzians"], "Y = Amplitude1 / (1 + ((X - Center1) / Width1)^2) + Amplitude2 / (1 + ((X - Center2) / Width2)^2)"),
    row(&["weibull_peak"], "Y = Amplitude * (Shape / Scale) * (X / Scale)^(Shape - 1) * exp(-(X / Scale)^Shape)"),
    row(&["sine_wave"], "Y = Amplitude * sin(2 * PI * X / Wavelength + PhaseShift) + Baseline"),
    row(&["standard_sine_wave"], "Y = Amplitude * sin(2 * PI * X / Wavelength + PhaseShift)"),
    row(&["damped_sine_wave"], "Y = Amplitude * exp(-K * X) * sin(2 * PI * X / Wavelength + PhaseShift)"),
    row(&["sinc_wave"], "U = 2 * PI * X / Wavelength\nY = IF(abs(U) < 1e-12, Amplitude, Amplitude * sin(U) / U)"),
    row(&["horizontal_line"], "Y = Mean"),
    row_tex(&["straight_line"], "Y = Slope * X + YIntercept", "Y = \\mathrm{Slope} \\cdot X + \\mathrm{YIntercept}"),
    row_tex(&["line_through_origin"], "Y = Slope * X", "Y = \\mathrm{Slope} \\cdot X"),
    row(&["pade_1_1"], "Y = (A0 + A1 * X) / (1 + B1 * X)"),
    row(&["two_lines_intersection"], "Y = YCross + Slope * (X - XCross)"),
    row(&["segmental_linear"], "Y = Intercept1 + Slope1 * min(X, X0) + Slope2 * max(0, X - X0)"),
    row(&["hinge_smooth_hyperbolic"], "D = X - X0\nY = Y0 + Slope1 * D + 0.5 * (Slope2 - Slope1) * (D + sqrt(D^2 + Delta^2) - abs(Delta))"),
    row(&["power_law"], "Y = a * X^b"),
    row(&["power_series_two_term"], "Y = A * X^B + C * X^D"),
    row(&["logarithmic_curve"], "Y = a * ln(X) + b"),
    row(&["semi_log_line"], "Y = Slope * log10(X) + YIntercept"),
    row(&["semilog_x_lin_y_log"], "Y = 10^(Slope * X + YIntercept)"),
    row(&["log_log_line"], "Y = 10^(Slope * log10(X) + LogYIntercept)"),
    row(&["probit_line"], "Y = 100 * normcdf(Slope * X + Intercept)"),
    row(&["classic_one_phase_decay"], "Y = Span * exp(-K * X) + Plateau"),
    row(&["classic_two_phase_decay"], "Y = Span1 * exp(-K1 * X) + Span2 * exp(-K2 * X) + Plateau"),
    row(&["classic_one_phase_association"], "Y = Ymax * (1 - exp(-K * X))"),
    row(&["classic_two_phase_association"], "Y = Ymax1 * (1 - exp(-K1 * X)) + Ymax2 * (1 - exp(-K2 * X))"),
    row(&["classic_exponential_growth"], "Y = Start * exp(K * X)"),
    row(&["classic_sine_wave"], "Y = Baseline + Amplitude * sin(2 * PI * Frequency * X + PhaseShift)"),
    // --- NIST StRD nonlinear benchmarks ---
    row(&["nist_misra1a", "nist_boxbod"], "Y = b1 * (1 - exp(-b2 * X))"),
    row(&["nist_chwirut1", "nist_chwirut2"], "Y = exp(-b1 * X) / (b2 + b3 * X)"),
    row(&["nist_lanczos1", "nist_lanczos2", "nist_lanczos3"], "Y = b1 * exp(-b2 * X) + b3 * exp(-b4 * X) + b5 * exp(-b6 * X)"),
    row(&["nist_gauss1", "nist_gauss2", "nist_gauss3"], "Y = b1 * exp(-b2 * X) + b3 * exp(-((X - b4) / b5)^2) + b6 * exp(-((X - b7) / b8)^2)"),
    row(&["nist_danwood"], "Y = b1 * X^b2"),
    row(&["nist_misra1b"], "Y = b1 * (1 - (1 + b2 * X / 2)^(-2))"),
    row(&["nist_kirby2"], "Y = (b1 + b2 * X + b3 * X^2) / (1 + b4 * X + b5 * X^2)"),
    row(&["nist_hahn1", "nist_thurber"], "Y = (b1 + b2 * X + b3 * X^2 + b4 * X^3) / (1 + b5 * X + b6 * X^2 + b7 * X^3)"),
    row(&["nist_nelson"], "Y = b1 - b2 * X1 * exp(-b3 * X2)"),
    row(&["nist_mgh17"], "Y = b1 + b2 * exp(-b4 * X) + b3 * exp(-b5 * X)"),
    row(&["nist_misra1c"], "Y = b1 * (1 - (1 + 2 * b2 * X)^(-0.5))"),
    row(&["nist_misra1d"], "Y = b1 * b2 * X / (1 + b2 * X)"),
    row(&["nist_roszman1"], "Y = b1 - b2 * X - atan(b3 / (X - b4)) / PI"),
    row(
        &["nist_enso"],
        "Y = b1 + b2 * cos(2 * PI * X / 12) + b3 * sin(2 * PI * X / 12) + b5 * cos(2 * PI * X / b4) + b6 * sin(2 * PI * X / b4) + b8 * cos(2 * PI * X / b7) + b9 * sin(2 * PI * X / b7)",
    ),
    row(&["nist_mgh09"], "Y = b1 * (X^2 + b2 * X) / (X^2 + b3 * X + b4)"),
    row(&["nist_rat42"], "Y = b1 / (1 + exp(b2 - b3 * X))"),
    row(&["nist_mgh10"], "Y = b1 * exp(b2 / (X + b3))"),
    row(&["nist_eckerle4"], "Y = (b1 / b2) * exp(-0.5 * ((X - b3) / b2)^2)"),
    row(&["nist_rat43"], "Y = b1 / (1 + exp(b2 - b3 * X))^(1 / b4)"),
    row(&["nist_bennett5"], "Y = b1 * (b2 + X)^(-1 / b3)"),
];

/// Look up the canonical DSL template and display formula metadata for a built-in equation ID.
#[must_use]
pub(super) fn builtin_equation_formula_impl(equation_id: &str) -> Option<BuiltinEquationFormula> {
    let canonical = canonical_builtin_equation_id(equation_id).unwrap_or(equation_id);
    if let Some(deg_s) = canonical.strip_prefix("polynomial_")
        && let Ok(deg) = deg_s.parse::<usize>()
        && (2..=6).contains(&deg)
    {
        let mut terms = vec![String::from("B0"), String::from("B1 * X")];
        for p in 2..=deg {
            terms.push(format!("B{p} * X^{p}"));
        }
        return Some(BuiltinEquationFormula {
            dsl_body: format!("Y = {}", terms.join(" + ")),
            dsl_transforms: None,
            display_plain: None,
            display_tex: None,
        });
    }
    if let Some(deg_s) = canonical.strip_prefix("centered_poly_")
        && let Ok(deg) = deg_s.parse::<usize>()
        && (1..=6).contains(&deg)
    {
        let mut terms = vec![String::from("B0")];
        for p in 1..=deg {
            if p == 1 {
                terms.push(String::from("B1 * (X - XCenter)"));
            } else {
                terms.push(format!("B{p} * (X - XCenter)^{p}"));
            }
        }
        return Some(BuiltinEquationFormula {
            dsl_body: format!("Y = {}", terms.join(" + ")),
            dsl_transforms: None,
            display_plain: None,
            display_tex: None,
        });
    }
    STATIC_FORMULAS.iter().find(|entry| entry.ids.contains(&canonical)).map(|entry| BuiltinEquationFormula {
        dsl_body: entry.dsl_body.to_owned(),
        dsl_transforms: entry.dsl_transforms,
        display_plain: entry.display_plain,
        display_tex: entry.display_tex,
    })
}
