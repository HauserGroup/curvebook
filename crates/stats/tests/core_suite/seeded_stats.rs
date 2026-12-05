//! Seeded R 4.6.1 generated statistical case-set tests (`R28.9`).
//!
//! Oracle case file:
//! - `crates/stats/tests/oracles/seeded_stats.json` (generated deterministically by
//!   `crates/stats/tests/reference/seeded_stats.R`, seed `280902`, bundled R 4.6.1
//!   `base`/`stats`/`survival`).

use curvebook_doc::{CoxTieMethod, SurvivalObservation, SurvivalStatus};
use curvebook_math::{ConfidenceLevel, DenseMatrix};
use curvebook_stats::anova::{KruskalWallisPMethod, kruskal_wallis_test_with_method, ordinary_one_way_anova, unequal_variance_one_way_anova};
use curvebook_stats::multiplicity::GroupComparisonInput;
use curvebook_stats::regression::{multiple_logistic_regression, multiple_poisson_regression};
use curvebook_stats::survival::{CoxSubject, compare_survival_curves, cox_ph_regression, kaplan_meier_curve};
use curvebook_stats::two_group::{MannWhitneyPMethod, mann_whitney_u_with_method, unpaired_t_test, welch_t_test, wilcoxon_matched_pairs};
use curvebook_testkit::oracle::{ActualValue, CaseFile};

const FILE: &str = "crates/stats/tests/oracles/seeded_stats.json";

fn oracles() -> CaseFile {
    CaseFile::from_json_str(FILE, include_str!("../oracles/seeded_stats.json")).unwrap()
}

fn design_matrix_with_intercept(rows: &[Vec<f64>]) -> (DenseMatrix, Vec<String>) {
    let n = rows.len();
    let p_pred = rows.first().map_or(0, Vec::len);
    let p = p_pred + 1;
    let mut data = Vec::with_capacity(n * p);
    for row in rows {
        data.push(1.0);
        data.extend_from_slice(row);
    }
    let mut names = Vec::with_capacity(p);
    names.push(String::from("Intercept"));
    for j in 1..=p_pred {
        names.push(format!("x{j}"));
    }
    (DenseMatrix::from_row_major(n, p, data).unwrap(), names)
}

fn make_surv_obs(times: &[f64], events: &[usize]) -> Vec<SurvivalObservation> {
    times
        .iter()
        .zip(events)
        .enumerate()
        .map(|(row, (&t, &e))| SurvivalObservation { time: t, status: if e != 0 { SurvivalStatus::Event } else { SurvivalStatus::Censored }, row })
        .collect()
}

#[test]
fn seeded_two_group_parametric_student_and_welch() {
    let cf = oracles();
    for id in [
        "two_group_unbalanced_random_1",
        "two_group_unbalanced_random_2",
        "two_group_heavily_tied",
        "two_group_near_degenerate_tiny_var",
        "two_group_large_offset",
    ] {
        let case = cf.case(id).unwrap();
        let a = case.input_f64_vec(FILE, "a").unwrap();
        let b = case.input_f64_vec(FILE, "b").unwrap();
        let st = unpaired_t_test(&a, &b, true, ConfidenceLevel::DEFAULT_95).unwrap();
        let we = welch_t_test(&a, &b, true, ConfidenceLevel::DEFAULT_95).unwrap();
        cf.assert_case(
            id,
            &[
                ("student_t", ActualValue::from(st.t_statistic)),
                ("student_df", ActualValue::from(st.df)),
                ("student_p", ActualValue::from(st.p_value)),
                ("student_ci_lo", ActualValue::from(st.ci.0)),
                ("student_ci_hi", ActualValue::from(st.ci.1)),
                ("welch_t", ActualValue::from(we.t_statistic)),
                ("welch_df", ActualValue::from(we.df)),
                ("welch_p", ActualValue::from(we.p_value)),
                ("welch_ci_lo", ActualValue::from(we.ci.0)),
                ("welch_ci_hi", ActualValue::from(we.ci.1)),
            ],
        );
    }
}

#[test]
fn seeded_two_group_nonparametric_mann_whitney_and_wilcoxon() {
    let cf = oracles();
    for id in ["mann_whitney_untied_small", "mann_whitney_tied_unbalanced", "mann_whitney_near_degenerate_ties"] {
        let case = cf.case(id).unwrap();
        let a = case.input_f64_vec(FILE, "a").unwrap();
        let b = case.input_f64_vec(FILE, "b").unwrap();
        let exact = case.setting_bool(FILE, "exact").unwrap();
        let method = if exact { MannWhitneyPMethod::Auto } else { MannWhitneyPMethod::Asymptotic };
        let res = mann_whitney_u_with_method(&a, &b, true, ConfidenceLevel::DEFAULT_95, method).unwrap();
        cf.assert_case(id, &[("u_a", ActualValue::from(res.u_a)), ("p_value", ActualValue::from(res.p_value))]);
    }
    for id in ["wilcoxon_paired_untied_small", "wilcoxon_paired_ties_and_zeros_1", "wilcoxon_paired_ties_and_zeros_2"] {
        let case = cf.case(id).unwrap();
        let a = case.input_f64_vec(FILE, "a").unwrap();
        let b = case.input_f64_vec(FILE, "b").unwrap();
        let res = wilcoxon_matched_pairs(&a, &b, true, ConfidenceLevel::DEFAULT_95, false).unwrap();
        cf.assert_case(id, &[("w_plus", ActualValue::from(res.w_plus)), ("p_value", ActualValue::from(res.p_value))]);
    }
}

#[test]
fn seeded_one_way_anova_welch_and_kruskal_wallis() {
    let cf = oracles();
    for id in
        ["anova_unbalanced_3grp", "anova_unbalanced_5grp_ties", "anova_near_degenerate_small_n", "anova_large_offset", "anova_kruskal_heavy_ties"]
    {
        let case = cf.case(id).unwrap();
        let groups_owned = case.input_f64_matrix(FILE, "groups").unwrap();
        let include_welch = case.setting_bool(FILE, "include_welch").unwrap();

        let labels: Vec<String> = (0..groups_owned.len()).map(|i| format!("G{}", i + 1)).collect();
        let named_slices: Vec<(&str, &[f64])> = labels.iter().zip(&groups_owned).map(|(l, g)| (l.as_str(), g.as_slice())).collect();
        let raw_slices: Vec<&[f64]> = groups_owned.iter().map(Vec::as_slice).collect();

        let ord = ordinary_one_way_anova(&named_slices, ConfidenceLevel::DEFAULT_95).unwrap();
        let kw = kruskal_wallis_test_with_method(&raw_slices, KruskalWallisPMethod::Asymptotic).unwrap();

        let mut actuals = vec![
            ("ss_between", ActualValue::from(ord.ss_between)),
            ("ss_within", ActualValue::from(ord.ss_within)),
            ("f_stat", ActualValue::from(ord.f_statistic)),
            ("f_p", ActualValue::from(ord.p_value)),
            ("kw_h", ActualValue::from(kw.h_statistic)),
            ("kw_p", ActualValue::from(kw.p_value)),
        ];

        if include_welch {
            let group_inputs: Vec<GroupComparisonInput> = ord
                .group_labels
                .iter()
                .enumerate()
                .map(|(i, l)| GroupComparisonInput {
                    index: i,
                    label: l.clone(),
                    n: ord.group_n[i] as f64,
                    mean: ord.group_means[i],
                    sd: ord.group_sds[i],
                })
                .collect();
            let w = unequal_variance_one_way_anova(&group_inputs).unwrap();
            actuals.push(("welch_w", ActualValue::from(w.welch_w)));
            actuals.push(("welch_df2", ActualValue::from(w.welch_df2)));
            actuals.push(("welch_p", ActualValue::from(w.welch_p)));
        }

        cf.assert_case(id, &actuals);
    }
}

#[test]
fn seeded_poisson_and_logistic_glms() {
    let cf = oracles();
    for id in ["poisson_glm_seeded_1", "poisson_glm_seeded_2_sparse", "poisson_glm_seeded_3_unbalanced_cov"] {
        let case = cf.case(id).unwrap();
        let x_rows = case.input_f64_matrix(FILE, "x").unwrap();
        let y = case.input_f64_vec(FILE, "y").unwrap();
        let (x_mat, names) = design_matrix_with_intercept(&x_rows);
        let res = multiple_poisson_regression(&x_mat, &y, &names, false, ConfidenceLevel::DEFAULT_95).unwrap();
        assert!(res.converged, "{id}: Poisson GLM did not converge");
        let betas: Vec<f64> = res.terms.iter().map(|t| t.beta).collect();
        let ses: Vec<f64> = res.terms.iter().map(|t| t.se).collect();
        let aic = -2.0 * res.log_lik_model + 2.0 * (res.terms.len() as f64);
        cf.assert_case(
            id,
            &[
                ("beta", ActualValue::from(betas)),
                ("se", ActualValue::from(ses)),
                ("deviance_residual", ActualValue::from(res.deviance_residual)),
                ("deviance_null", ActualValue::from(res.deviance_null)),
                ("aic", ActualValue::from(aic)),
            ],
        );
    }

    for id in ["logistic_glm_seeded_1", "logistic_glm_seeded_2_rare_events", "logistic_glm_seeded_3_correlated_preds"] {
        let case = cf.case(id).unwrap();
        let x_rows = case.input_f64_matrix(FILE, "x").unwrap();
        let y = case.input_f64_vec(FILE, "y").unwrap();
        let (x_mat, names) = design_matrix_with_intercept(&x_rows);
        let res = multiple_logistic_regression(&x_mat, &y, &names, false, ConfidenceLevel::DEFAULT_95).unwrap();
        assert!(res.converged, "{id}: Logistic GLM did not converge");
        let betas: Vec<f64> = res.terms.iter().map(|t| t.beta).collect();
        let ses: Vec<f64> = res.terms.iter().map(|t| t.se).collect();
        let aic = -2.0 * res.log_lik_model + 2.0 * (res.terms.len() as f64);
        cf.assert_case(
            id,
            &[
                ("beta", ActualValue::from(betas)),
                ("se", ActualValue::from(ses)),
                ("deviance_residual", ActualValue::from(res.deviance_residual)),
                ("deviance_null", ActualValue::from(res.deviance_null)),
                ("aic", ActualValue::from(aic)),
            ],
        );
    }
}

#[test]
fn seeded_survival_km_logrank_and_cox_ph() {
    let cf = oracles();

    // 2-arm KM & log-rank
    {
        let id = "km_logrank_unbalanced_ties_1";
        let case = cf.case(id).unwrap();
        let obs_a = make_surv_obs(&case.input_f64_vec(FILE, "time_a").unwrap(), &case.input_usize_vec(FILE, "event_a").unwrap());
        let obs_b = make_surv_obs(&case.input_f64_vec(FILE, "time_b").unwrap(), &case.input_usize_vec(FILE, "event_b").unwrap());
        let km_a = kaplan_meier_curve("A", &obs_a, true, ConfidenceLevel::DEFAULT_95).unwrap();
        let km_b = kaplan_meier_curve("B", &obs_b, true, ConfidenceLevel::DEFAULT_95).unwrap();
        let lr = compare_survival_curves(&[obs_a.as_slice(), obs_b.as_slice()], false).unwrap();
        let km_a_times: Vec<f64> = km_a.steps.iter().filter(|s| s.time > 0.0).map(|s| s.time).collect();
        let km_a_surv: Vec<f64> = km_a.steps.iter().filter(|s| s.time > 0.0).map(|s| s.survival).collect();
        let km_b_times: Vec<f64> = km_b.steps.iter().filter(|s| s.time > 0.0).map(|s| s.time).collect();
        let km_b_surv: Vec<f64> = km_b.steps.iter().filter(|s| s.time > 0.0).map(|s| s.survival).collect();
        cf.assert_case(
            id,
            &[
                ("km_a_times", ActualValue::from(km_a_times)),
                ("km_a_surv", ActualValue::from(km_a_surv)),
                ("km_b_times", ActualValue::from(km_b_times)),
                ("km_b_surv", ActualValue::from(km_b_surv)),
                ("logrank_chi2", ActualValue::from(lr.chi_square)),
                ("logrank_p", ActualValue::from(lr.p_value)),
            ],
        );
    }

    // 3-arm KM & log-rank with heavy censoring
    {
        let id = "km_logrank_3arm_heavy_censoring";
        let case = cf.case(id).unwrap();
        let obs_a = make_surv_obs(&case.input_f64_vec(FILE, "time_a").unwrap(), &case.input_usize_vec(FILE, "event_a").unwrap());
        let obs_b = make_surv_obs(&case.input_f64_vec(FILE, "time_b").unwrap(), &case.input_usize_vec(FILE, "event_b").unwrap());
        let obs_c = make_surv_obs(&case.input_f64_vec(FILE, "time_c").unwrap(), &case.input_usize_vec(FILE, "event_c").unwrap());
        let km_a = kaplan_meier_curve("A", &obs_a, true, ConfidenceLevel::DEFAULT_95).unwrap();
        let lr = compare_survival_curves(&[obs_a.as_slice(), obs_b.as_slice(), obs_c.as_slice()], false).unwrap();
        let km_a_times: Vec<f64> = km_a.steps.iter().filter(|s| s.time > 0.0).map(|s| s.time).collect();
        let km_a_surv: Vec<f64> = km_a.steps.iter().filter(|s| s.time > 0.0).map(|s| s.survival).collect();
        cf.assert_case(
            id,
            &[
                ("km_a_times", ActualValue::from(km_a_times)),
                ("km_a_surv", ActualValue::from(km_a_surv)),
                ("logrank_chi2", ActualValue::from(lr.chi_square)),
                ("logrank_p", ActualValue::from(lr.p_value)),
            ],
        );
    }

    // Cox PH (Efron and Breslow)
    for id in
        ["cox_ph_seeded_efron_untied", "cox_ph_seeded_efron_heavy_ties", "cox_ph_seeded_breslow_heavy_ties", "cox_ph_seeded_unbalanced_heavy_censor"]
    {
        let case = cf.case(id).unwrap();
        let times = case.input_f64_vec(FILE, "time").unwrap();
        let events = case.input_usize_vec(FILE, "event").unwrap();
        let x_rows = case.input_f64_matrix(FILE, "x").unwrap();
        let ties_str = case.setting_str(FILE, "ties").unwrap();
        let tie_method = match ties_str {
            "efron" => CoxTieMethod::Efron,
            "breslow" => CoxTieMethod::Breslow,
            other => panic!("unexpected Cox tie method: {other}"),
        };
        let p = x_rows.first().map_or(0, Vec::len);
        let names: Vec<String> = (1..=p).map(|j| format!("x{j}")).collect();
        let subjects: Vec<CoxSubject> =
            times.iter().zip(&events).zip(x_rows).map(|((&t, &e), covs)| CoxSubject { time: t, event: e != 0, x: covs }).collect();
        let res = cox_ph_regression(&subjects, &names, tie_method, ConfidenceLevel::DEFAULT_95).unwrap();
        assert!(res.converged, "{id}: Cox PH did not converge");
        let betas: Vec<f64> = res.covariates.iter().map(|c| c.beta).collect();
        let ses: Vec<f64> = res.covariates.iter().map(|c| c.se).collect();
        cf.assert_case(
            id,
            &[
                ("beta", ActualValue::from(betas)),
                ("se", ActualValue::from(ses)),
                ("loglik_null", ActualValue::from(res.log_lik_null)),
                ("loglik_model", ActualValue::from(res.log_lik_model)),
                ("lr_chi2", ActualValue::from(res.likelihood_ratio_chi2)),
            ],
        );
    }
}
