//! Interactions entered without all their main effects must fit the full model that was asked for.
//!
//! Rank and maximized log-likelihood do not depend on contrast coding, so R 4.6.1 `glm` and
//! `survival::coxph` (which alias redundant columns themselves) are an independent check of the
//! marginality rule of Wilkinson & Rogers (1973), *J. R. Stat. Soc. C*, 22(3), 392–399.

use curvebook_doc::{CoxTieMethod, FormulaTerm, ModelFormulaSpec};
use curvebook_math::ConfidenceLevel;
use curvebook_stats::formula_design::{CategoricalCoding, FormulaPredictorColumn, compile_formula_design};
use curvebook_stats::regression::{multiple_logistic_regression, multiple_poisson_regression};
use curvebook_stats::survival::{CoxSubject, cox_ph_regression};
use curvebook_testkit::oracle::CaseFile;

const DATA_CASE: &str = "logistic_g_x__h_x";

fn load_oracles() -> CaseFile {
    CaseFile::from_json_str("crates/stats/tests/oracles/formula_interaction_coding.json", include_str!("../oracles/formula_interaction_coding.json"))
        .unwrap()
}

fn parse_formula(rhs: &str, cox: bool) -> ModelFormulaSpec {
    let column = |name: &str| ["g", "h", "k", "x"].iter().position(|c| *c == name).unwrap();
    let mut spec = ModelFormulaSpec { include_intercept: !cox, terms: Vec::new() };
    for term in rhs.split(" + ") {
        match term.split(':').collect::<Vec<_>>()[..] {
            ["0"] => spec.include_intercept = false,
            [a] => spec.terms.push(FormulaTerm::Main(column(a))),
            [a, b] => spec.terms.push(FormulaTerm::Interaction2(column(a), column(b))),
            _ => panic!("unsupported term {term}"),
        }
    }
    spec
}

fn level_codes(labels: &[String]) -> (Vec<String>, Vec<usize>) {
    let mut levels = labels.to_vec();
    levels.sort();
    levels.dedup();
    let codes = labels.iter().map(|l| levels.iter().position(|v| v == l).unwrap()).collect();
    (levels, codes)
}

#[test]
fn interactions_without_main_effects_match_r_rank_and_log_likelihood() {
    let oracles = load_oracles();
    let data = oracles.case(DATA_CASE).unwrap();
    let nums = |key: &str| data.input_f64_vec(&oracles.file, key).unwrap();
    let factors: Vec<_> = ["g", "h", "k"].iter().map(|key| level_codes(&data.input_str_vec(&oracles.file, key).unwrap())).collect();
    let x = nums("x");
    let preds = [
        FormulaPredictorColumn::Categorical { name: "g", levels: &factors[0].0, level_indices: &factors[0].1 },
        FormulaPredictorColumn::Categorical { name: "h", levels: &factors[1].0, level_indices: &factors[1].1 },
        FormulaPredictorColumn::Categorical { name: "k", levels: &factors[2].0, level_indices: &factors[2].1 },
        FormulaPredictorColumn::Continuous { name: "x", values: &x },
    ];
    let (y_binary, y_count, time, status) = (nums("y_binary"), nums("y_count"), nums("time"), nums("status"));
    let conf = ConfidenceLevel::DEFAULT_95;

    let mut failures = Vec::new();
    for case in &oracles.cases {
        let family = case.setting_str(&oracles.file, "family").unwrap();
        let spec = parse_formula(case.input_str(&oracles.file, "formula").unwrap(), family == "cox");
        let coding = if family == "cox" { CategoricalCoding::ReferenceFirst } else { CategoricalCoding::ReferenceFirstNoInterceptFull };
        let design = compile_formula_design(&preds, &spec, coding).unwrap();
        let (rank, cols) = (design.numerical_rank().unwrap(), design.matrix.ncols());
        let expected_rank = case.assertion(&oracles.file, "rank").unwrap().expected.as_finite_f64().unwrap();
        if rank as f64 != expected_rank || cols != rank {
            failures.push(format!("{}: {cols} columns of rank {rank}, R rank {expected_rank}", case.id));
            continue;
        }
        let log_lik = match family {
            "logistic" => multiple_logistic_regression(&design.matrix, &y_binary, &design.column_names, false, conf).unwrap().log_lik_model,
            "poisson" => multiple_poisson_regression(&design.matrix, &y_count, &design.column_names, false, conf).unwrap().log_lik_model,
            _ => {
                let subjects: Vec<CoxSubject> = (0..time.len())
                    .map(|r| CoxSubject { time: time[r], event: status[r] == 1.0, x: (0..cols).map(|c| design.matrix.get(r, c).unwrap()).collect() })
                    .collect();
                cox_ph_regression(&subjects, &design.column_names, CoxTieMethod::Efron, conf).unwrap().log_lik_model
            }
        };
        oracles.assert_assertion(&case.id, "log_likelihood", log_lik);
    }
    assert!(failures.is_empty(), "designs do not span the requested model:\n{}", failures.join("\n"));
}
