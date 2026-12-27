//! Repeated-measures factorial ANOVA fits the terms an explicit formula names, or refuses it.

use std::sync::LazyLock;

use crate::common::*;
use curvebook_doc::*;
use curvebook_stats_anova::classical_rm_fits_requested_terms;
use curvebook_stats_core::StatsError;
use curvebook_testkit::oracle::{ActualValue, CaseFile};

static ORACLES: LazyLock<CaseFile> = LazyLock::new(|| {
    CaseFile::from_json_str("crates/stats/tests/oracles/mixed_reml.json", include_str!("../../../stats/tests/oracles/mixed_reml.json"))
        .expect("valid mixed_reml.json")
});

const A: FormulaTerm = FormulaTerm::Main(0);
const B: FormulaTerm = FormulaTerm::Main(1);
const C: FormulaTerm = FormulaTerm::Main(2);
const AB: FormulaTerm = FormulaTerm::Interaction2(0, 1);
const AC: FormulaTerm = FormulaTerm::Interaction2(0, 2);
const BC: FormulaTerm = FormulaTerm::Interaction2(1, 2);
const ABC: FormulaTerm = FormulaTerm::Interaction3(0, 1, 2);

fn formula(terms: &[FormulaTerm]) -> Option<ModelFormulaSpec> {
    Some(ModelFormulaSpec { include_intercept: true, terms: terms.to_vec() })
}

fn case_sheet(case_id: &str) -> DataSheet {
    let grid = ORACLES.case(case_id).unwrap().input_value("mixed_reml.json", "grid").unwrap();
    let mut entries = Vec::new();
    let subjects = grid.as_array().unwrap();
    for (s, columns) in subjects.iter().enumerate() {
        for (ab, rows) in columns.as_array().unwrap().iter().enumerate() {
            for (r, value) in rows.as_array().unwrap().iter().enumerate() {
                if let Some(y) = value.as_f64() {
                    entries.push((s, ab / 2, ab % 2, r, y));
                }
            }
        }
    }
    build_3way_grouped(case_id, 3, subjects.len(), &entries)
}

fn reml(design: RepeatedMeasuresDesign) -> FactorialAnovaSpec {
    FactorialAnovaSpec {
        three_way: true,
        max_interaction_order: 3,
        repeated_measures: design,
        mixed_effects_reml: true,
        formula: formula(&[A, B, C, AC]),
        ..FactorialAnovaSpec::default()
    }
}

fn run(sheet: &DataSheet, spec: FactorialAnovaSpec) -> Result<ResultSheet, StatsError> {
    run_kind(sheet, AnalysisKind::FactorialAnova(spec))
}

const TERMS: [(&str, &str); 4] = [("a", "A"), ("b", "B"), ("c", "C"), ("ac", "A × C")];

fn term_values(res: &ResultSheet, parts: [(&str, &str); 3]) -> Vec<(String, ActualValue)> {
    TERMS
        .iter()
        .flat_map(|(key, term)| parts.map(|(suffix, name)| (format!("{key}_{suffix}"), scalar(res, &format!("{term}: {name}")).into())))
        .collect()
}

fn assert_values(case_id: &str, values: &[(String, ActualValue)]) {
    let values: Vec<(&str, ActualValue)> = values.iter().map(|(name, value)| (name.as_str(), value.clone())).collect();
    ORACLES.assert_case(case_id, &values);
}

fn fitted_terms(res: &ResultSheet) -> Vec<&str> {
    res.scalars.iter().filter_map(|s| s.key.strip_suffix(": F")).collect()
}

#[test]
fn selective_formula_reml_matches_r() {
    let row = RepeatedMeasuresDesign::RowFactorMatched;
    let kr = [("kr_f", "F"), ("kr_df", "Kenward-Roger df"), ("kr_p", "P")];
    let satterthwaite = |spec: FactorialAnovaSpec| FactorialAnovaSpec { df_method: MixedModelDfMethod::Satterthwaite, ..spec };

    // Complete data: leaving out A × B, B × C and A × B × C moves their variation to the error terms.
    let id = "selective_formula_three_way_balanced_aov";
    let res = run(&case_sheet(id), reml(row)).unwrap();
    assert_eq!(fitted_terms(&res), ["A", "B", "C", "A × C"]);
    assert_values(id, &term_values(&res, [("f", "F"), ("df", "Kenward-Roger df"), ("p", "P")]));

    let id = "selective_formula_three_way_missing_lme";
    let sheet = case_sheet(id);
    let res = run(&sheet, reml(row)).unwrap();
    let wald = run(&sheet, satterthwaite(reml(row))).unwrap();
    let mut values = term_values(&res, kr);
    values.push((String::from("full_log_lik"), full_reml_loglik(&res, 39).into()));
    values.push((String::from("sigma2_subject"), scalar(&res, "REML sigma^2 (subject)").into()));
    values.push((String::from("sigma2_residual"), scalar(&res, "REML sigma^2 (residual)").into()));
    values.extend(TERMS.map(|(key, term)| (format!("{key}_wald_f"), scalar(&wald, &format!("{term}: F")).into())));
    assert_values(id, &values);

    let id = "selective_formula_three_way_missing_unstructured_gls";
    let spec = FactorialAnovaSpec { residual_covariance: ResidualCovariance::Unstructured, ..reml(row) };
    let res = run(&case_sheet(id), spec).unwrap();
    let mut values = term_values(&res, kr);
    values.push((String::from("full_log_lik"), full_reml_loglik(&res, 39).into()));
    assert_values(id, &values);

    let id = "selective_formula_three_way_missing_ar1_gls";
    let spec = FactorialAnovaSpec { residual_covariance: ResidualCovariance::Ar1, ..reml(row) };
    let res = run(&case_sheet(id), satterthwaite(spec)).unwrap();
    let mut values: Vec<(String, ActualValue)> =
        TERMS.map(|(key, term)| (format!("{key}_wald_f"), scalar(&res, &format!("{term}: F")).into())).into();
    values.push((String::from("full_log_lik"), full_reml_loglik(&res, 39).into()));
    assert_values(id, &values);

    let id = "selective_formula_three_way_both_matched_missing";
    let res = run(&case_sheet(id), reml(RepeatedMeasuresDesign::BothFactorsMatched)).unwrap();
    let mut values = term_values(&res, kr);
    values.push((String::from("full_log_lik"), full_reml_loglik(&res, 50).into()));
    assert_values(id, &values);

    let id = "selective_formula_two_way_time_only_aov";
    let spec = FactorialAnovaSpec { three_way: false, max_interaction_order: 2, formula: formula(&[A]), ..reml(row) };
    let sheet = case_sheet(id);
    let res = run_kind_sel(&sheet, AnalysisKind::FactorialAnova(spec), vec![0, 1]).unwrap();
    assert_eq!(fitted_terms(&res), ["C"], "the row factor of this table is called C");
    ORACLES.assert_case(
        id,
        &[("time_f", scalar(&res, "C: F").into()), ("time_df", scalar(&res, "C: Kenward-Roger df").into()), ("time_p", scalar(&res, "C: P").into())],
    );
}

/// The fitted effects follow the formula in follow-up comparisons too: B has no main effect here, so
/// it has no comparisons, and A keeps those of the fitted model.
#[test]
fn selective_formula_reml_compares_only_modelled_effects() {
    let sheet = case_sheet("selective_formula_three_way_balanced_aov");
    let multiplicity = MultiplicitySpec { method: MultiplicityMethod::Bonferroni, ..MultiplicitySpec::default() };
    let spec = FactorialAnovaSpec { formula: formula(&[A, C]), multiplicity, ..reml(RepeatedMeasuresDesign::RowFactorMatched) };
    let res = run(&sheet, spec).unwrap();
    assert_eq!(fitted_terms(&res), ["A", "C"]);
    assert!(!res.pairwise_comparisons.is_empty());
    for pair in &res.pairwise_comparisons {
        assert_ne!(pair.estimate_diff, Some(0.0), "{} vs {}: no comparison of a factor that is not in the model", pair.label_a, pair.label_b);
    }
    assert_all_sheet_numbers_finite(&res, "A + C");

    let control = MultiplicitySpec { method: MultiplicityMethod::Dunnett { control_column: 0 }, ..MultiplicitySpec::default() };
    let spec = FactorialAnovaSpec { formula: formula(&[A, C]), multiplicity: control, ..reml(RepeatedMeasuresDesign::RowFactorMatched) };
    let err = run(&sheet, FactorialAnovaSpec { control_factor: Some(1), ..spec.clone() }).unwrap_err();
    assert!(matches!(err, StatsError::IncompatibleAnalysisSpec { expected } if expected.contains("in the model formula")), "{err:?}");
    assert!(!run(&sheet, FactorialAnovaSpec { control_factor: Some(0), ..spec }).unwrap().pairwise_comparisons.is_empty());
}

#[test]
fn repeated_measures_formula_runs_exactly_or_is_refused() {
    let full = [A, B, C, AB, AC, BC, ABC];
    let sheet = case_sheet("selective_formula_three_way_balanced_aov");
    let classical = |three_way: bool, terms: &[FormulaTerm]| FactorialAnovaSpec {
        three_way,
        max_interaction_order: if three_way { 3 } else { 2 },
        repeated_measures: RepeatedMeasuresDesign::RowFactorMatched,
        sphericity_correction: RmSphericityCorrection::GreenhouseGeisser,
        formula: formula(terms),
        ..FactorialAnovaSpec::default()
    };
    let refused = |spec: FactorialAnovaSpec, reason: &str| match run(&sheet, spec) {
        Err(StatsError::IncompatibleAnalysisSpec { expected }) => assert!(expected.contains(reason), "{expected}"),
        other => panic!("{reason}: {other:?}"),
    };

    // A formula that spells out a model classical ANOVA fits gives that model.
    let numbers = |res: &ResultSheet| -> Vec<(String, f64)> { res.scalars.iter().map(|s| (s.key.clone(), s.value)).collect() };
    let without = |spec: &FactorialAnovaSpec, order: usize| FactorialAnovaSpec { formula: None, max_interaction_order: order, ..spec.clone() };
    for (spec, order) in [(classical(true, &full), 3), (classical(false, &[B, A]), 1), (classical(false, &[A, B, AB]), 2)] {
        let expected = run(&sheet, without(&spec, order)).unwrap();
        assert!(classical_rm_fits_requested_terms(&spec), "{spec:?}");
        assert_eq!(numbers(&run(&sheet, spec).unwrap()), numbers(&expected));
    }

    for (spec, reason) in [
        (classical(true, &[A, B, C, AC]), "full three-way model"),
        (classical(true, &[A, B, C]), "full three-way model"),
        (classical(false, &[A]), "mixed_effects_reml = true"),
    ] {
        assert!(!classical_rm_fits_requested_terms(&spec), "{spec:?}");
        refused(spec, reason);
    }
    // Type I sums of squares depend on the order of the terms, which classical ANOVA fixes.
    refused(FactorialAnovaSpec { ss_type: SumOfSquaresType::TypeI, ..classical(false, &[B, A]) }, "mixed_effects_reml = true");

    let reml = reml(RepeatedMeasuresDesign::RowFactorMatched);
    refused(FactorialAnovaSpec { formula: formula(&[A, B, AC]), ..reml.clone() }, "lower-order interactions");
    refused(FactorialAnovaSpec { formula: formula(&[A, B, C, AB, AC, ABC]), ..reml.clone() }, "lower-order interactions");
    let no_intercept = ModelFormulaSpec { include_intercept: false, terms: full.to_vec() };
    refused(FactorialAnovaSpec { formula: Some(no_intercept), ..reml.clone() }, "intercept");
    let err = run(&sheet, FactorialAnovaSpec { formula: formula(&[A, FormulaTerm::Main(3)]), ..reml }).unwrap_err();
    assert!(matches!(err, StatsError::MissingColumn { index: 3 }), "{err:?}");
}
