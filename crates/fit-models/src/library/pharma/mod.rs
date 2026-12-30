//! Pharmacology, Dose–Response, Receptor Binding, and Enzyme Kinetics built-in equations.
//!
//! Includes analytical gradients, smart data-driven initial parameter estimates, default
//! domain bounds, and derived scalar transformations (`EC50`, `IC50`, `Span`, `Ki`, `Km`).
//!
//! Every equation family cites the published source of its functional form in short
//! `Author (Year)` form on its model struct; the full references are collected here. Where the
//! library's parameterisation differs from the original paper (e.g. `log10` concentration on X,
//! `Bottom` / `Top` / `LogEC50` / `HillSlope`), the struct comment names the textbook that uses the
//! library's parameterisation (usually Motulsky & Christopoulos 2004).
//!
//! References:
//! - Hill, A. V. (1910). The possible effects of the aggregation of the molecules of hæmoglobin on
//!   its dissociation curves. *Journal of Physiology* 40:iv–vii.
//! - Motulsky, H. J., & Christopoulos, A. (2004). *Fitting Models to Biological Data Using Linear
//!   and Nonlinear Regression: A Practical Guide to Curve Fitting*. New York: Oxford University Press.
//! - Richards, F. J. (1959). A flexible growth function for empirical use. *Journal of
//!   Experimental Botany* 10. doi:10.1093/jxb/10.2.290.
//! - Gottschalk, P. G., & Dunn, J. R. (2005). The five-parameter logistic: a characterization and
//!   comparison with the four-parameter logistic. *Analytical Biochemistry* 343:54–65.
//!   doi:10.1016/j.ab.2005.04.035.
//! - Liao, J. J. Z., & Liu, R. (2009). Re-parameterization of five-parameter logistic function.
//!   *Journal of Chemometrics* 23:248–253. doi:10.1002/cem.1218.
//! - Sebaugh, J. L. (2011). Guidelines for accurate EC50/IC50 estimation. *Pharmaceutical
//!   Statistics* 10:128–134. doi:10.1002/pst.426.
//! - Gaddum, J. H. (1937). The quantitative effects of antagonistic drugs. *Journal of Physiology*
//!   89:7P–9P.
//! - Arunlakshana, O., & Schild, H. O. (1959). Some quantitative uses of drug antagonists.
//!   *British Journal of Pharmacology and Chemotherapy* 14:48–58.
//! - Colquhoun, D. (2007). Why the Schild method is better than Schild realised. *Trends in
//!   Pharmacological Sciences* 28:608–614. doi:10.1016/j.tips.2007.09.011.
//! - Lew, M. J., & Angus, J. A. (1995). Analysis of competitive agonist–antagonist interactions by
//!   nonlinear regression. *Trends in Pharmacological Sciences* 16:328–337.
//! - Ehlert, F. J. (1988). Estimation of the affinities of allosteric ligands using radioligand
//!   binding and pharmacological null methods. *Molecular Pharmacology* 33:187–194.
//! - Christopoulos, A., & Kenakin, T. (2002). G protein-coupled receptor allosterism and
//!   complexing. *Pharmacological Reviews* 54:323–374. doi:10.1124/pr.54.2.323.
//! - Black, J. W., & Leff, P. (1983). Operational models of pharmacological agonism. *Proceedings
//!   of the Royal Society of London, Series B* 220:141–162.
//! - Black, J. W., Leff, P., Shankley, N. P., & Wood, J. (1985). An operational model of
//!   pharmacological agonism: the effect of E/\[A\] curve shape on agonist dissociation constant
//!   estimation. *British Journal of Pharmacology* 84:561–571. doi:10.1111/j.1476-5381.1985.tb12941.x.
//! - Langmuir, I. (1918). The adsorption of gases on plane surfaces of glass, mica and platinum.
//!   *Journal of the American Chemical Society* 40:1361–1403.
//! - Hulme, E. C., & Trevethick, M. A. (2010). Ligand binding assays at equilibrium: validation and
//!   interpretation. *British Journal of Pharmacology* 161:1219–1237.
//!   doi:10.1111/j.1476-5381.2009.00604.x.
//! - Cheng, Y., & Prusoff, W. H. (1973). Relationship between the inhibition constant (KI) and the
//!   concentration of inhibitor which causes 50 per cent inhibition (I50) of an enzymatic reaction.
//!   *Biochemical Pharmacology* 22:3099–3108. doi:10.1016/0006-2952(73)90196-2.
//! - DeBlasi, A., O'Reilly, K., & Motulsky, H. J. (1989). Calculating receptor number from binding
//!   experiments using same compound as radioligand and competitor. *Trends in Pharmacological
//!   Sciences* 10:227–229.
//! - Swillens, S. (1995). Interpretation of binding curves obtained with high receptor
//!   concentrations: practical aid for computer analysis. *Molecular Pharmacology* 47:1197–1203.
//! - Wang, Z.-X. (1995). An exact mathematical expression for describing competitive binding of two
//!   different ligands to a protein molecule. *FEBS Letters* 360:111–114.
//! - Motulsky, H. J., & Mahan, L. C. (1984). The kinetics of competitive radioligand binding
//!   predicted by the law of mass action. *Molecular Pharmacology* 25:1–9.
//! - Michaelis, L., & Menten, M. L. (1913). Die Kinetik der Invertinwirkung. *Biochemische
//!   Zeitschrift* 49:333–369.
//! - Haldane, J. B. S. (1930). *Enzymes*. London: Longmans, Green.
//! - Segel, I. H. (1975). *Enzyme Kinetics: Behavior and Analysis of Rapid Equilibrium and
//!   Steady-State Enzyme Systems*. New York: Wiley.
//! - Cornish-Bowden, A. (1974). A simple graphical method for determining the inhibition constants
//!   of mixed, uncompetitive and non-competitive inhibitors. *Biochemical Journal* 137(1):143–144.
//!   doi:10.1042/bj1370143.
//! - Morrison, J. F. (1969). Kinetics of the reversible inhibition of enzyme-catalysed reactions by
//!   tight-binding inhibitors. *Biochimica et Biophysica Acta* 185:269–286.

mod binding;
mod dose_response;
mod enzyme;
mod operational;

use binding::{
    AllostericModulatorCompetition, AllostericModulatorSaturation, AssocThenDissoc, AssociationOneConc, AssociationTwoConc, CompetitionOneSiteKi,
    CompetitionTwoSiteKi, CompetitionTwoSiteLog, DissociationOnePhase, HomologousOneSiteCompetition, MotulskyMahanKinetics, OneSiteBinding,
    OneSiteCompetitionLigandDepletion, OneSiteSpecificLigandDepletion, OneSiteTotalAndNsGlobal, OneSiteTotalLigandDepletion, TwoSiteBinding,
    TwoSiteTotalAndNsGlobal,
};
use dose_response::{
    AbsoluteIc50, BellShapedDoseResponse, BiphasicDoseResponse, DoseResponseEcF, LinearDoseResponse, LogDoseResponse, RichardsFivePl,
};
use enzyme::{AllostericSigmoidal, EnzymeInhibMode, EnzymeInhibition, MichaelisMenten, MorrisonKi, SubstrateInhibition};
use operational::{AllostericEc50Shift, Ec50ShiftRatio, GaddumSchild, GaddumSchildUnity, OperationalAgonism, OperationalDepletion};

use crate::library::{BuiltinEquationSpec, ModelMeta, ParametricModel, data_x_min_max, estimate_x_at_ymid, resolve_from_specs, spec_ids};
use crate::types::{DataPoint, EquationCategory};
use curvebook_doc::{CiBound, ParameterRule, ParameterScope};

/// Ordered single-source-of-truth registrations for the pharmacology / biochemistry equation family.
pub(crate) const PHARMA_SPECS: &[BuiltinEquationSpec] = &[
    // Dose-Response Stimulation
    BuiltinEquationSpec::new("log_agonist_vs_response_3pl", &["log_agonist_vs_response", "ec50_3pl"], || {
        Box::new(LogDoseResponse {
            meta: ModelMeta::new(
                "log_agonist_vs_response_3pl",
                "log(agonist) vs. response (three parameters)",
                EquationCategory::DoseResponseStimulation,
                &["Bottom", "Top", "LogEC50"],
            ),
            variable_slope: false,
            is_inhibition: false,
            normalized: false,
        })
    }),
    BuiltinEquationSpec::new("log_agonist_vs_response_4pl", &["log_agonist_vs_response_variable_slope", "4pl"], || {
        Box::new(LogDoseResponse {
            meta: ModelMeta::new(
                "log_agonist_vs_response_4pl",
                "log(agonist) vs. response, variable Hill slope (four parameters)",
                EquationCategory::DoseResponseStimulation,
                &["Bottom", "Top", "LogEC50", "HillSlope"],
            ),
            variable_slope: true,
            is_inhibition: false,
            normalized: false,
        })
    }),
    BuiltinEquationSpec::new("log_agonist_vs_response_normalized", &[], || {
        Box::new(LogDoseResponse {
            meta: ModelMeta::new(
                "log_agonist_vs_response_normalized",
                "log(agonist) vs. normalized response",
                EquationCategory::DoseResponseStimulation,
                &["LogEC50"],
            ),
            variable_slope: false,
            is_inhibition: false,
            normalized: true,
        })
    }),
    BuiltinEquationSpec::new("log_agonist_vs_response_normalized_var", &[], || {
        Box::new(LogDoseResponse {
            meta: ModelMeta::new(
                "log_agonist_vs_response_normalized_var",
                "log(agonist) vs. normalized response, variable Hill slope",
                EquationCategory::DoseResponseStimulation,
                &["LogEC50", "HillSlope"],
            ),
            variable_slope: true,
            is_inhibition: false,
            normalized: true,
        })
    }),
    BuiltinEquationSpec::new("agonist_vs_response_3pl", &["agonist_vs_response"], || {
        Box::new(LinearDoseResponse {
            meta: ModelMeta::new(
                "agonist_vs_response_3pl",
                "[Agonist] vs. response (three parameters)",
                EquationCategory::DoseResponseStimulation,
                &["Bottom", "Top", "EC50"],
            ),
            variable_slope: false,
            is_inhibition: false,
            normalized: false,
        })
    }),
    BuiltinEquationSpec::new("agonist_vs_response_4pl", &[], || {
        Box::new(LinearDoseResponse {
            meta: ModelMeta::new(
                "agonist_vs_response_4pl",
                "[Agonist] vs. response, variable Hill slope (four parameters)",
                EquationCategory::DoseResponseStimulation,
                &["Bottom", "Top", "EC50", "HillSlope"],
            ),
            variable_slope: true,
            is_inhibition: false,
            normalized: false,
        })
    }),
    BuiltinEquationSpec::new("agonist_vs_response_normalized", &[], || {
        Box::new(LinearDoseResponse {
            meta: ModelMeta::new(
                "agonist_vs_response_normalized",
                "[Agonist] vs. normalized response",
                EquationCategory::DoseResponseStimulation,
                &["EC50"],
            ),
            variable_slope: false,
            is_inhibition: false,
            normalized: true,
        })
    }),
    BuiltinEquationSpec::new("agonist_vs_response_normalized_var", &[], || {
        Box::new(LinearDoseResponse {
            meta: ModelMeta::new(
                "agonist_vs_response_normalized_var",
                "[Agonist] vs. normalized response, variable Hill slope",
                EquationCategory::DoseResponseStimulation,
                &["EC50", "HillSlope"],
            ),
            variable_slope: true,
            is_inhibition: false,
            normalized: true,
        })
    }),
    BuiltinEquationSpec::new("log_agonist_vs_response_5pl", &["5pl"], || {
        Box::new(RichardsFivePl {
            meta: ModelMeta::new(
                "log_agonist_vs_response_5pl",
                "Asymmetric (five parameters) log(agonist) vs. response",
                EquationCategory::DoseResponseStimulation,
                &["Bottom", "Top", "LogEC50", "HillSlope", "S"],
            ),
            log_x: true,
        })
    }),
    BuiltinEquationSpec::new("agonist_vs_response_5pl", &[], || {
        Box::new(RichardsFivePl {
            meta: ModelMeta::new(
                "agonist_vs_response_5pl",
                "Asymmetric (five parameters) [Agonist] vs. response",
                EquationCategory::DoseResponseStimulation,
                &["Bottom", "Top", "EC50", "HillSlope", "S"],
            ),
            log_x: false,
        })
    }),
    BuiltinEquationSpec::new("bell_shaped_dose_response", &[], || {
        Box::new(BellShapedDoseResponse {
            meta: ModelMeta::new(
                "bell_shaped_dose_response",
                "Bell-shaped dose-response",
                EquationCategory::DoseResponseStimulation,
                &["Plateau1", "Plateau2", "Dip", "LogEC50_1", "LogEC50_2", "nH1", "nH2"],
            ),
            log_x: true,
        })
    }),
    BuiltinEquationSpec::new("bell_shaped_dose_response_conc", &[], || {
        Box::new(BellShapedDoseResponse {
            meta: ModelMeta::new(
                "bell_shaped_dose_response_conc",
                "Bell-shaped dose-response ([Agonist])",
                EquationCategory::DoseResponseStimulation,
                &["Plateau1", "Plateau2", "Dip", "EC50_1", "EC50_2", "nH1", "nH2"],
            ),
            log_x: false,
        })
    }),
    BuiltinEquationSpec::new("biphasic_dose_response", &[], || {
        Box::new(BiphasicDoseResponse {
            meta: ModelMeta::new(
                "biphasic_dose_response",
                "Biphasic dose-response",
                EquationCategory::DoseResponseStimulation,
                &["Bottom", "Top", "Frac", "LogEC50_1", "LogEC50_2", "nH1", "nH2"],
            ),
            log_x: true,
        })
    }),
    BuiltinEquationSpec::new("biphasic_dose_response_conc", &[], || {
        Box::new(BiphasicDoseResponse {
            meta: ModelMeta::new(
                "biphasic_dose_response_conc",
                "Biphasic dose-response ([Agonist])",
                EquationCategory::DoseResponseStimulation,
                &["Bottom", "Top", "Frac", "EC50_1", "EC50_2", "nH1", "nH2"],
            ),
            log_x: false,
        })
    }),
    BuiltinEquationSpec::new("log_agonist_vs_response_ecf", &["ecf"], || {
        Box::new(DoseResponseEcF {
            meta: ModelMeta::new(
                "log_agonist_vs_response_ecf",
                "ECanything (log(agonist) vs. response)",
                EquationCategory::DoseResponseStimulation,
                &["Bottom", "Top", "LogECF", "HillSlope", "F"],
            ),
            log_x: true,
        })
    }),
    BuiltinEquationSpec::new("agonist_vs_response_ecf", &[], || {
        Box::new(DoseResponseEcF {
            meta: ModelMeta::new(
                "agonist_vs_response_ecf",
                "ECanything ([Agonist] vs. response)",
                EquationCategory::DoseResponseStimulation,
                &["Bottom", "Top", "ECF", "HillSlope", "F"],
            ),
            log_x: false,
        })
    }),
    BuiltinEquationSpec::new("ec50_shift_gaddum_schild", &["gaddum_schild"], || {
        Box::new(GaddumSchild {
            meta: ModelMeta::new(
                "ec50_shift_gaddum_schild",
                "Gaddum/Schild EC50 shift",
                EquationCategory::DoseResponseStimulation,
                &["Bottom", "Top", "LogEC50", "HillSlope", "pA2", "SchildSlope", "AntagConc"],
            ),
            log_x: true,
        })
    }),
    BuiltinEquationSpec::new("ec50_shift_gaddum_schild_conc", &[], || {
        Box::new(GaddumSchild {
            meta: ModelMeta::new(
                "ec50_shift_gaddum_schild_conc",
                "Gaddum/Schild EC50 shift ([Agonist])",
                EquationCategory::DoseResponseStimulation,
                &["Bottom", "Top", "EC50", "HillSlope", "pA2", "SchildSlope", "AntagConc"],
            ),
            log_x: false,
        })
    }),
    BuiltinEquationSpec::new("ec50_shift_gaddum_schild_unity_log", &[], || {
        Box::new(GaddumSchildUnity {
            meta: ModelMeta::new(
                "ec50_shift_gaddum_schild_unity_log",
                "Gaddum/Schild EC50 shift, Schild slope = 1 (log[A])",
                EquationCategory::DoseResponseStimulation,
                &["Bottom", "Top", "LogEC50", "HillSlope", "pKB", "AntagConc"],
            ),
            log_x: true,
        })
    }),
    BuiltinEquationSpec::new("ec50_shift_gaddum_schild_unity_conc", &[], || {
        Box::new(GaddumSchildUnity {
            meta: ModelMeta::new(
                "ec50_shift_gaddum_schild_unity_conc",
                "Gaddum/Schild EC50 shift, Schild slope = 1 ([A])",
                EquationCategory::DoseResponseStimulation,
                &["Bottom", "Top", "EC50", "HillSlope", "pKB", "AntagConc"],
            ),
            log_x: false,
        })
    }),
    BuiltinEquationSpec::new("ec50_shift_ratio_log", &[], || {
        Box::new(Ec50ShiftRatio {
            meta: ModelMeta::new(
                "ec50_shift_ratio_log",
                "EC50 shift ratio (log[A])",
                EquationCategory::DoseResponseStimulation,
                &["Bottom", "Top", "LogEC50Control", "HillSlope", "EC50Ratio"],
            ),
            log_x: true,
        })
    }),
    BuiltinEquationSpec::new("ec50_shift_ratio_conc", &[], || {
        Box::new(Ec50ShiftRatio {
            meta: ModelMeta::new(
                "ec50_shift_ratio_conc",
                "EC50 shift ratio ([A])",
                EquationCategory::DoseResponseStimulation,
                &["Bottom", "Top", "EC50Control", "HillSlope", "EC50Ratio"],
            ),
            log_x: false,
        })
    }),
    BuiltinEquationSpec::new("allosteric_ec50_shift", &[], || {
        Box::new(AllostericEc50Shift {
            meta: ModelMeta::new(
                "allosteric_ec50_shift",
                "Allosteric EC50 shift",
                EquationCategory::DoseResponseStimulation,
                &["Bottom", "Top", "LogEC50", "HillSlope", "LogKB", "Logalpha", "ModConc"],
            ),
            log_x: true,
        })
    }),
    BuiltinEquationSpec::new("allosteric_ec50_shift_conc", &[], || {
        Box::new(AllostericEc50Shift {
            meta: ModelMeta::new(
                "allosteric_ec50_shift_conc",
                "Allosteric EC50 shift ([Agonist])",
                EquationCategory::DoseResponseStimulation,
                &["Bottom", "Top", "EC50", "HillSlope", "Kb", "alpha", "ModConc"],
            ),
            log_x: false,
        })
    }),
    BuiltinEquationSpec::new("operational_model_agonist", &[], || {
        Box::new(OperationalAgonism {
            meta: ModelMeta::new(
                "operational_model_agonist",
                "Black–Leff operational model, partial agonist",
                EquationCategory::DoseResponseStimulation,
                &["Basal", "EffectMax", "LogEC50", "LogKA", "LogTau", "n"],
            ),
            log_x: true,
        })
    }),
    BuiltinEquationSpec::new("operational_model_agonist_conc", &[], || {
        Box::new(OperationalAgonism {
            meta: ModelMeta::new(
                "operational_model_agonist_conc",
                "Black\u{2013}Leff operational model, partial agonist ([A])",
                EquationCategory::DoseResponseStimulation,
                &["Basal", "EffectMax", "EC50", "KA", "Tau", "n"],
            ),
            log_x: false,
        })
    }),
    BuiltinEquationSpec::new("operational_model_depletion_log", &[], || {
        Box::new(OperationalDepletion {
            meta: ModelMeta::new(
                "operational_model_depletion_log",
                "Black\u{2013}Leff operational model, receptor depletion (log[A])",
                EquationCategory::DoseResponseStimulation,
                &["Basal", "EffectMax", "LogKA", "LogTau", "n"],
            ),
            log_x: true,
        })
    }),
    BuiltinEquationSpec::new("operational_model_depletion_conc", &[], || {
        Box::new(OperationalDepletion {
            meta: ModelMeta::new(
                "operational_model_depletion_conc",
                "Black\u{2013}Leff operational model, receptor depletion ([A])",
                EquationCategory::DoseResponseStimulation,
                &["Basal", "EffectMax", "KA", "Tau", "n"],
            ),
            log_x: false,
        })
    }),
    // Dose-Response Inhibition
    BuiltinEquationSpec::new("log_inhibitor_vs_response_3pl", &["log_inhibitor_vs_response", "ic50_3pl"], || {
        Box::new(LogDoseResponse {
            meta: ModelMeta::new(
                "log_inhibitor_vs_response_3pl",
                "log(inhibitor) vs. response (three parameters)",
                EquationCategory::DoseResponseInhibition,
                &["Bottom", "Top", "LogIC50"],
            ),
            variable_slope: false,
            is_inhibition: true,
            normalized: false,
        })
    }),
    BuiltinEquationSpec::new("log_inhibitor_vs_response_4pl", &["log_inhibitor_vs_response_variable_slope"], || {
        Box::new(LogDoseResponse {
            meta: ModelMeta::new(
                "log_inhibitor_vs_response_4pl",
                "log(inhibitor) vs. response, variable Hill slope (four parameters)",
                EquationCategory::DoseResponseInhibition,
                &["Bottom", "Top", "LogIC50", "HillSlope"],
            ),
            variable_slope: true,
            is_inhibition: true,
            normalized: false,
        })
    }),
    BuiltinEquationSpec::new("log_inhibitor_vs_response_normalized", &[], || {
        Box::new(LogDoseResponse {
            meta: ModelMeta::new(
                "log_inhibitor_vs_response_normalized",
                "log(inhibitor) vs. normalized response",
                EquationCategory::DoseResponseInhibition,
                &["LogIC50"],
            ),
            variable_slope: false,
            is_inhibition: true,
            normalized: true,
        })
    }),
    BuiltinEquationSpec::new("log_inhibitor_vs_response_normalized_var", &[], || {
        Box::new(LogDoseResponse {
            meta: ModelMeta::new(
                "log_inhibitor_vs_response_normalized_var",
                "log(inhibitor) vs. normalized response, variable Hill slope",
                EquationCategory::DoseResponseInhibition,
                &["LogIC50", "HillSlope"],
            ),
            variable_slope: true,
            is_inhibition: true,
            normalized: true,
        })
    }),
    BuiltinEquationSpec::new("inhibitor_vs_response_3pl", &["inhibitor_vs_response"], || {
        Box::new(LinearDoseResponse {
            meta: ModelMeta::new(
                "inhibitor_vs_response_3pl",
                "[Inhibitor] vs. response (three parameters)",
                EquationCategory::DoseResponseInhibition,
                &["Bottom", "Top", "IC50"],
            ),
            variable_slope: false,
            is_inhibition: true,
            normalized: false,
        })
    }),
    BuiltinEquationSpec::new("inhibitor_vs_response_4pl", &[], || {
        Box::new(LinearDoseResponse {
            meta: ModelMeta::new(
                "inhibitor_vs_response_4pl",
                "[Inhibitor] vs. response, variable Hill slope (four parameters)",
                EquationCategory::DoseResponseInhibition,
                &["Bottom", "Top", "IC50", "HillSlope"],
            ),
            variable_slope: true,
            is_inhibition: true,
            normalized: false,
        })
    }),
    BuiltinEquationSpec::new("inhibitor_vs_response_normalized", &[], || {
        Box::new(LinearDoseResponse {
            meta: ModelMeta::new(
                "inhibitor_vs_response_normalized",
                "[Inhibitor] vs. normalized response",
                EquationCategory::DoseResponseInhibition,
                &["IC50"],
            ),
            variable_slope: false,
            is_inhibition: true,
            normalized: true,
        })
    }),
    BuiltinEquationSpec::new("inhibitor_vs_response_normalized_var", &[], || {
        Box::new(LinearDoseResponse {
            meta: ModelMeta::new(
                "inhibitor_vs_response_normalized_var",
                "[Inhibitor] vs. normalized response, variable Hill slope",
                EquationCategory::DoseResponseInhibition,
                &["IC50", "HillSlope"],
            ),
            variable_slope: true,
            is_inhibition: true,
            normalized: true,
        })
    }),
    BuiltinEquationSpec::new("absolute_ic50_4pl", &[], || {
        Box::new(AbsoluteIc50 {
            meta: ModelMeta::new(
                "absolute_ic50_4pl",
                "Absolute IC50, four parameter",
                EquationCategory::DoseResponseInhibition,
                &["Bottom", "Top", "LogIC50", "HillSlope", "Control0", "Control100"],
            ),
            log_x: true,
        })
    }),
    BuiltinEquationSpec::new("absolute_ic50_4pl_conc", &[], || {
        Box::new(AbsoluteIc50 {
            meta: ModelMeta::new(
                "absolute_ic50_4pl_conc",
                "Absolute IC50, four parameter ([Inhibitor])",
                EquationCategory::DoseResponseInhibition,
                &["Bottom", "Top", "IC50", "HillSlope", "Control0", "Control100"],
            ),
            log_x: false,
        })
    }),
    // Receptor Binding
    BuiltinEquationSpec::new("one_site_specific_binding", &[], || {
        Box::new(OneSiteBinding {
            meta: ModelMeta::new("one_site_specific_binding", "One-site specific binding", EquationCategory::ReceptorBinding, &["Bmax", "Kd"]),
            with_hill: false,
            with_ns: false,
        })
    }),
    BuiltinEquationSpec::new("one_site_specific_hill", &[], || {
        Box::new(OneSiteBinding {
            meta: ModelMeta::new(
                "one_site_specific_hill",
                "One-site specific binding with Hill slope",
                EquationCategory::ReceptorBinding,
                &["Bmax", "Kd", "h"],
            ),
            with_hill: true,
            with_ns: false,
        })
    }),
    BuiltinEquationSpec::new("one_site_total_and_ns", &[], || {
        Box::new(OneSiteBinding {
            meta: ModelMeta::new(
                "one_site_total_and_ns",
                "One-site total and nonspecific binding",
                EquationCategory::ReceptorBinding,
                &["Bmax", "Kd", "NS", "Background"],
            ),
            with_hill: false,
            with_ns: true,
        })
    }),
    BuiltinEquationSpec::new("one_site_total_and_ns_global", &[], || Box::new(OneSiteTotalAndNsGlobal)),
    BuiltinEquationSpec::new("two_site_total_and_ns_global", &[], || Box::new(TwoSiteTotalAndNsGlobal)),
    BuiltinEquationSpec::new("one_site_specific_ligand_depletion", &[], || Box::new(OneSiteSpecificLigandDepletion)),
    BuiltinEquationSpec::new("one_site_total_ligand_depletion", &[], || Box::new(OneSiteTotalLigandDepletion)),
    BuiltinEquationSpec::new("one_site_competition_ligand_depletion", &[], || Box::new(OneSiteCompetitionLigandDepletion)),
    BuiltinEquationSpec::new("allosteric_modulator_saturation", &[], || Box::new(AllostericModulatorSaturation)),
    BuiltinEquationSpec::new("allosteric_modulator_competition", &[], || Box::new(AllostericModulatorCompetition)),
    BuiltinEquationSpec::new("homologous_one_site_competition", &[], || Box::new(HomologousOneSiteCompetition)),
    BuiltinEquationSpec::new("two_sites_specific_binding", &[], || {
        Box::new(TwoSiteBinding {
            meta: ModelMeta::new(
                "two_sites_specific_binding",
                "Two-site specific binding",
                EquationCategory::ReceptorBinding,
                &["BmaxHi", "KdHi", "BmaxLo", "KdLo"],
            ),
            with_grad_and_bounds: false,
        })
    }),
    BuiltinEquationSpec::new("one_site_fit_ki", &[], || Box::new(CompetitionOneSiteKi)),
    BuiltinEquationSpec::new("one_site_fit_logic50", &[], || {
        Box::new(LogDoseResponse {
            meta: ModelMeta::new(
                "one_site_fit_logic50",
                "One-site competitive binding (logIC50)",
                EquationCategory::ReceptorBinding,
                &["Bottom", "Top", "LogIC50"],
            ),
            variable_slope: false,
            is_inhibition: true,
            normalized: false,
        })
    }),
    BuiltinEquationSpec::new("two_sites_fit_logic50", &[], || {
        Box::new(CompetitionTwoSiteLog {
            meta: ModelMeta::new(
                "two_sites_fit_logic50",
                "Two-site competitive binding (logIC50)",
                EquationCategory::ReceptorBinding,
                &["Bottom", "Top", "FractionHi", "LogIC50_Hi", "LogIC50_Lo"],
            ),
            classic: false,
        })
    }),
    BuiltinEquationSpec::new("two_sites_fit_ki", &[], || Box::new(CompetitionTwoSiteKi)),
    BuiltinEquationSpec::new("dissociation_one_phase", &[], || Box::new(DissociationOnePhase)),
    BuiltinEquationSpec::new("association_kinetics_one_conc", &[], || Box::new(AssociationOneConc)),
    BuiltinEquationSpec::new("association_kinetics_two_conc", &[], || Box::new(AssociationTwoConc)),
    BuiltinEquationSpec::new("assoc_then_dissoc", &[], || Box::new(AssocThenDissoc)),
    BuiltinEquationSpec::new("motulsky_mahan_kinetics", &[], || Box::new(MotulskyMahanKinetics)),
    // Enzyme Kinetics
    BuiltinEquationSpec::new("michaelis_menten", &[], || {
        Box::new(MichaelisMenten {
            meta: ModelMeta::new("michaelis_menten", "Michaelis-Menten", EquationCategory::EnzymeKinetics, &["Vmax", "Km"]),
            kcat_mode: false,
        })
    }),
    BuiltinEquationSpec::new("kcat_enzyme_kinetics", &["kcat"], || {
        Box::new(MichaelisMenten {
            meta: ModelMeta::new("kcat_enzyme_kinetics", "kcat", EquationCategory::EnzymeKinetics, &["kcat", "Km", "Et"]),
            kcat_mode: true,
        })
    }),
    BuiltinEquationSpec::new("allosteric_sigmoidal_kinetics", &["allosteric_sigmoidal"], || Box::new(AllostericSigmoidal)),
    BuiltinEquationSpec::new("substrate_inhibition", &[], || Box::new(SubstrateInhibition)),
    BuiltinEquationSpec::new("competitive_inhibition", &[], || {
        Box::new(EnzymeInhibition {
            meta: ModelMeta::new("competitive_inhibition", "Competitive inhibition", EquationCategory::EnzymeKinetics, &["Vmax", "Km", "Ki", "I"]),
            mode: EnzymeInhibMode::Competitive,
        })
    }),
    BuiltinEquationSpec::new("noncompetitive_inhibition", &[], || {
        Box::new(EnzymeInhibition {
            meta: ModelMeta::new(
                "noncompetitive_inhibition",
                "Noncompetitive inhibition",
                EquationCategory::EnzymeKinetics,
                &["Vmax", "Km", "Ki", "I"],
            ),
            mode: EnzymeInhibMode::Noncompetitive,
        })
    }),
    BuiltinEquationSpec::new("uncompetitive_inhibition", &[], || {
        Box::new(EnzymeInhibition {
            meta: ModelMeta::new(
                "uncompetitive_inhibition",
                "Uncompetitive inhibition",
                EquationCategory::EnzymeKinetics,
                &["Vmax", "Km", "alphaKi", "I"],
            ),
            mode: EnzymeInhibMode::Uncompetitive,
        })
    }),
    BuiltinEquationSpec::new("mixed_model_inhibition", &[], || {
        Box::new(EnzymeInhibition {
            meta: ModelMeta::new(
                "mixed_model_inhibition",
                "Mixed model inhibition",
                EquationCategory::EnzymeKinetics,
                &["Vmax", "Km", "Ki", "Alpha", "I"],
            ),
            mode: EnzymeInhibMode::Mixed,
        })
    }),
    BuiltinEquationSpec::new("morrison_tight_binding_ki", &["morrison"], || Box::new(MorrisonKi)),
    // Classic Legacy Reparameterizations
    BuiltinEquationSpec::new("classic_one_site_binding", &[], || {
        Box::new(OneSiteBinding {
            meta: ModelMeta::new(
                "classic_one_site_binding",
                "One-site binding (hyperbola, classic)",
                EquationCategory::ReceptorBinding,
                &["Bmax", "Kd"],
            ),
            with_hill: false,
            with_ns: false,
        })
    }),
    BuiltinEquationSpec::new("classic_two_site_binding", &[], || {
        Box::new(TwoSiteBinding {
            meta: ModelMeta::new(
                "classic_two_site_binding",
                "Two-site binding (classic)",
                EquationCategory::ReceptorBinding,
                &["Bmax1", "Kd1", "Bmax2", "Kd2"],
            ),
            with_grad_and_bounds: true,
        })
    }),
    BuiltinEquationSpec::new("classic_sigmoidal_dose_response", &[], || {
        Box::new(LogDoseResponse {
            meta: ModelMeta::new(
                "classic_sigmoidal_dose_response",
                "Sigmoidal dose-response (classic)",
                EquationCategory::DoseResponseStimulation,
                &["Bottom", "Top", "LogEC50"],
            ),
            variable_slope: false,
            is_inhibition: false,
            normalized: false,
        })
    }),
    BuiltinEquationSpec::new("classic_sigmoidal_dose_response_variable_slope", &[], || {
        Box::new(LogDoseResponse {
            meta: ModelMeta::new(
                "classic_sigmoidal_dose_response_variable_slope",
                "Sigmoidal dose-response, variable slope (classic)",
                EquationCategory::DoseResponseStimulation,
                &["Bottom", "Top", "LogEC50", "HillSlope"],
            ),
            variable_slope: true,
            is_inhibition: false,
            normalized: false,
        })
    }),
    BuiltinEquationSpec::new("classic_one_site_competition", &[], || {
        Box::new(LogDoseResponse {
            meta: ModelMeta::new(
                "classic_one_site_competition",
                "One-site competition (classic)",
                EquationCategory::ReceptorBinding,
                &["Bottom", "Top", "LogEC50"],
            ),
            variable_slope: false,
            is_inhibition: true,
            normalized: false,
        })
    }),
    BuiltinEquationSpec::new("classic_two_site_competition", &[], || {
        Box::new(CompetitionTwoSiteLog {
            meta: ModelMeta::new(
                "classic_two_site_competition",
                "Two-site competition (classic)",
                EquationCategory::ReceptorBinding,
                &["Bottom", "Top", "Fraction_1", "LogEC50_1", "LogEC50_2"],
            ),
            classic: true,
        })
    }),
];

const PHARMA_EQUATION_ID_ARRAY: [&str; PHARMA_SPECS.len()] = spec_ids::<{ PHARMA_SPECS.len() }>(PHARMA_SPECS);

/// Canonical IDs exposed by the pharmacology / biochemistry equation catalog.
pub const PHARMA_EQUATION_IDS: &[&str] = &PHARMA_EQUATION_ID_ARRAY;

#[inline]
pub(super) fn safe_pow10(exp: f64) -> Option<f64> {
    if !exp.is_finite() || !(-300.0..=300.0).contains(&exp) {
        return None;
    }
    let v = 10.0_f64.powf(exp);
    if v.is_finite() { Some(v) } else { None }
}

/// Back-transformed derived scalars for `one_site_fit_ki` (Cheng & Prusoff 1973; Christopoulos 1998).
/// Optimization stays on the `log10 Ki` scale; `Ki = 10^LogKi` guards `|LogKi| > 300` against underflow/overflow.
pub(super) fn one_site_ki_derived(params: &[f64]) -> Vec<crate::DerivedScalar> {
    let mut out = Vec::new();
    if let [top, bottom, log_ki, hot_conc, hot_kd, ..] = *params {
        if let Some(ki) = safe_pow10(log_ki) {
            crate::library::push_finite_scalar(&mut out, "Ki", ki);
        }
        if hot_conc >= 0.0 && hot_kd > 0.0 && log_ki.is_finite() {
            crate::library::push_finite_scalar(&mut out, "LogIC50", log_ki + crate::library::log10_1p(hot_conc / hot_kd));
        }
        if top.is_finite() && bottom.is_finite() {
            crate::library::push_finite_scalar(&mut out, "Span", top - bottom);
        }
    }
    out
}

#[inline]
pub(super) fn sigmoid_from_log_x(x: f64, log_c50: f64, slope: f64) -> Option<(f64, f64)> {
    let arg = (log_c50 - x) * slope;
    if !arg.is_finite() {
        return None;
    }
    let exp_ln10 = arg * core::f64::consts::LN_10;
    if exp_ln10 > 700.0 {
        return Some((0.0, f64::INFINITY));
    }
    if exp_ln10 < -700.0 {
        return Some((1.0, 0.0));
    }
    let p = 10.0_f64.powf(arg);
    let sig = 1.0 / (1.0 + p);
    if sig.is_finite() { Some((sig, p)) } else { None }
}

/// Resolve any pharmacology equation ID (with friendly aliases) into a [`ParametricModel`].
#[must_use]
pub fn resolve_pharma_model(norm_id: &str) -> Option<Box<dyn ParametricModel>> {
    resolve_from_specs(PHARMA_SPECS, norm_id)
}

pub(super) fn constant_rule(name: &str, value: f64) -> ParameterRule {
    ParameterRule { name: name.to_owned(), scope: ParameterScope::Constant(value), initial_override: None, lower_bound: None, upper_bound: None }
}

pub(super) use crate::library::positive_or_default;

/// Positive linear-concentration midpoint seed preserving nanomolar/picomolar scales down to
/// `min_floor` (falling back to `0.5 * xmax.max(1e-12)` when the midpoint is non-positive).
pub(super) fn estimate_positive_x_midpoint(points: &[DataPoint], min_floor: f64) -> f64 {
    let raw = estimate_x_at_ymid(points);
    if raw.is_finite() && raw > 0.0 {
        raw.max(min_floor)
    } else {
        let (_, xmax) = data_x_min_max(points);
        let fallback = if xmax.is_finite() && xmax > 0.0 { 0.5 * xmax } else { 0.5 * 1e-12 };
        fallback.max(min_floor)
    }
}

/// Strictly positive `(x_lo, x_hi)` concentration span for multi-phase linear-concentration seeds.
pub(super) fn positive_x_range(points: &[DataPoint]) -> (f64, f64) {
    let mut x_lo = f64::INFINITY;
    let mut x_hi = 0.0_f64;
    for p in points {
        let x = p.x0();
        if x.is_finite() && x > 0.0 {
            x_lo = x_lo.min(x);
            x_hi = x_hi.max(x);
        }
    }
    if !x_lo.is_finite() || x_hi <= 0.0 {
        (1e-6, 1e-5)
    } else {
        let lo = x_lo.max(1e-30);
        let hi = x_hi.max(lo * 10.0);
        (lo, hi)
    }
}

/// Determine whether `(x, y)` exhibits a downward trend via OLS covariance sign.
pub(super) fn estimate_curve_is_falling(points: &[DataPoint]) -> bool {
    let mut count = 0_usize;
    let mut sum_x = 0.0_f64;
    let mut sum_y = 0.0_f64;
    for p in points {
        let x = p.x0();
        if x.is_finite() && p.y.is_finite() {
            sum_x += x;
            sum_y += p.y;
            count += 1;
        }
    }
    if count < 2 {
        return false;
    }
    let n = count as f64;
    let mean_x = sum_x / n;
    let mean_y = sum_y / n;
    let mut cov = 0.0_f64;
    let mut var_x = 0.0_f64;
    for p in points {
        let x = p.x0();
        if x.is_finite() && p.y.is_finite() {
            let dx = x - mean_x;
            cov += dx * (p.y - mean_y);
            var_x += dx * dx;
        }
    }
    var_x > 0.0 && cov < 0.0
}

/// Convert a confidence interval on `pKB = -log10(KB)` into the corresponding confidence
/// interval on `KB = 10^(-pKB)`, reversing lower and upper bound ordering upon sign negation.
///
/// Reference: Arunlakshana & Schild (1959); Colquhoun (2007).
#[must_use]
pub fn kb_ci_from_pkb_ci(pkb_lower: CiBound, pkb_upper: CiBound) -> (CiBound, CiBound) {
    let kb_lower = match pkb_upper {
        CiBound::Finite(u) => safe_pow10(-u).map_or(CiBound::Open, CiBound::Finite),
        CiBound::Open => CiBound::Open,
        CiBound::Unavailable => CiBound::Unavailable,
    };
    let kb_upper = match pkb_lower {
        CiBound::Finite(l) => safe_pow10(-l).map_or(CiBound::Open, CiBound::Finite),
        CiBound::Open => CiBound::Open,
        CiBound::Unavailable => CiBound::Unavailable,
    };
    (kb_lower, kb_upper)
}

#[inline]
pub(super) fn sigmoid_from_conc(c: f64, c50: f64, hill: f64) -> Option<f64> {
    if !c.is_finite() || c < 0.0 || !c50.is_finite() || c50 <= 0.0 || !hill.is_finite() {
        return None;
    }
    if c == 0.0 {
        return Some(if hill > 0.0 {
            0.0
        } else if hill < 0.0 {
            1.0
        } else {
            0.5
        });
    }
    let log_ratio = hill * crate::library::ln_ratio(c50, c);
    if !log_ratio.is_finite() {
        return None;
    }
    if log_ratio > 700.0 {
        return Some(0.0);
    }
    if log_ratio < -700.0 {
        return Some(1.0);
    }
    let p = log_ratio.exp();
    let sig = 1.0 / (1.0 + p);
    sig.is_finite().then_some(sig)
}

pub(super) fn shared_global_rule(name: &str) -> ParameterRule {
    ParameterRule { name: name.to_owned(), scope: ParameterScope::SharedGlobal, initial_override: None, lower_bound: None, upper_bound: None }
}

#[cfg(test)]
mod tests {
    use super::{PHARMA_EQUATION_IDS, resolve_pharma_model};

    /// Display names are written in CurveBook's own words (AGENTS.md › clean-room: no copied
    /// equation wording), so none uses the "Family -- Variant" separator style.
    #[test]
    fn display_names_use_own_wording() {
        for id in PHARMA_EQUATION_IDS {
            let model = resolve_pharma_model(id).unwrap_or_else(|| panic!("{id} does not resolve"));
            assert!(!model.name().contains(" -- "), "{id} uses the ` -- ` separator: {}", model.name());
        }
    }

    #[test]
    fn renamed_equations_keep_their_ids() {
        let expected = [
            ("log_agonist_vs_response_4pl", "log(agonist) vs. response, variable Hill slope (four parameters)"),
            ("log_agonist_vs_response_normalized_var", "log(agonist) vs. normalized response, variable Hill slope"),
            ("log_inhibitor_vs_response_4pl", "log(inhibitor) vs. response, variable Hill slope (four parameters)"),
            ("log_inhibitor_vs_response_normalized_var", "log(inhibitor) vs. normalized response, variable Hill slope"),
            ("agonist_vs_response_4pl", "[Agonist] vs. response, variable Hill slope (four parameters)"),
            ("inhibitor_vs_response_4pl", "[Inhibitor] vs. response, variable Hill slope (four parameters)"),
            ("one_site_specific_binding", "One-site specific binding"),
            ("one_site_specific_hill", "One-site specific binding with Hill slope"),
            ("one_site_total_and_ns", "One-site total and nonspecific binding"),
            ("one_site_fit_logic50", "One-site competitive binding (logIC50)"),
            ("operational_model_agonist", "Black\u{2013}Leff operational model, partial agonist"),
            ("two_sites_specific_binding", "Two-site specific binding"),
            ("one_site_fit_ki", "One-site competitive binding, Ki by Cheng\u{2013}Prusoff"),
            ("two_sites_fit_ki", "Two-site competitive binding (Ki)"),
            ("dissociation_one_phase", "One-phase exponential dissociation"),
            ("association_kinetics_two_conc", "Association kinetics at multiple radioligand concentrations"),
        ];
        for (id, name) in expected {
            let model = resolve_pharma_model(id).unwrap_or_else(|| panic!("{id} does not resolve"));
            assert_eq!(model.id(), id);
            assert_eq!(model.name(), name);
        }
    }
}
