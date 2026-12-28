//! Methods-report regression tests for relative vs. absolute EC50/IC50 definitions (`SP6.2`)
//! and ROUT post-selection caveats (`SP3.2`).

use super::*;

#[test]
fn nonlinear_methods_report_states_relative_vs_absolute_ec50_and_rout_post_selection() {
    let xs = [-9.0, -8.5, -8.0, -7.5, -7.0, -6.5, -6.0, -5.5, -5.0, -4.5, -4.0, -3.5];
    let ys_ag: Vec<f64> = xs.iter().map(|&x| 5.0 + 95.0 / (1.0 + 10_f64.powf((-6.0 - x) * 1.0))).collect();
    let ys_in: Vec<f64> = xs.iter().map(|&x| 5.0 + 90.0 / (1.0 + 10_f64.powf((x + 6.0) * 1.2))).collect();
    let mut ys_out = ys_ag.clone();
    ys_out[6] += 80.0;

    let mut session = session_with(
        "Dose Definition & ROUT",
        vec![
            xy_sheet("xy-ag", "Agonist", "log[M]", &xs, &[("Response", &ys_ag)]),
            xy_sheet("xy-in", "Inhibitor", "log[M]", &xs, &[("Response", &ys_in)]),
            xy_sheet("xy-out", "Outlier", "log[M]", &xs, &[("Response", &ys_out)]),
        ],
    );

    let mut rel_spec = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
    rel_spec.profile_likelihood_ci = false;

    let mut abs_spec = NonlinearFitSpec::new("absolute_ic50_4pl");
    abs_spec.profile_likelihood_ci = false;
    abs_spec.parameter_rules.push(ParameterRule {
        name: "Control0".to_owned(),
        scope: ParameterScope::Constant(0.0),
        initial_override: None,
        lower_bound: None,
        upper_bound: None,
    });
    abs_spec.parameter_rules.push(ParameterRule {
        name: "Control100".to_owned(),
        scope: ParameterScope::Constant(100.0),
        initial_override: None,
        lower_bound: None,
        upper_bound: None,
    });

    let mut rout_elim = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
    rout_elim.profile_likelihood_ci = false;
    rout_elim.method = FitMethod::RoutOutlierElimination { fdr_q_percent: 1.0 };
    rout_elim.outlier_handling = OutlierHandling::Eliminate;

    let mut rout_count = rout_elim.clone();
    rout_count.outlier_handling = OutlierHandling::IdentifyAndCountOnly;

    let mut rout_clean = rout_elim.clone();
    rout_clean.outlier_handling = OutlierHandling::Eliminate;

    run_analysis(&mut session, "res-rel", "xy-ag", AnalysisKind::NonlinearRegression(Box::new(rel_spec)));
    run_analysis(&mut session, "res-abs", "xy-in", AnalysisKind::NonlinearRegression(Box::new(abs_spec)));
    run_analysis(&mut session, "res-rout-elim", "xy-out", AnalysisKind::NonlinearRegression(Box::new(rout_elim)));
    run_analysis(&mut session, "res-rout-count", "xy-out", AnalysisKind::NonlinearRegression(Box::new(rout_count)));
    run_analysis(&mut session, "res-rout-clean", "xy-ag", AnalysisKind::NonlinearRegression(Box::new(rout_clean)));

    let doc = session.document();
    assert!(!rs(&session, "res-rout-elim").eliminated_outliers.is_empty());
    assert!(rs(&session, "res-rout-count").eliminated_outliers.is_empty());
    assert!(rs(&session, "res-rout-clean").eliminated_outliers.is_empty());

    for scope in [ReportScope::Methods, ReportScope::FullReport] {
        for fmt in [ReportFormat::PlainText, ReportFormat::Markdown, ReportFormat::Latex] {
            let rel = generate_methods_report_with_scope(doc, &SheetId::new("res-rel"), fmt, scope).unwrap();
            assert_clean_room_prose(&rel);
            assert!(
                rel.contains("relative EC50") && rel.contains("Bottom and Top asymptotes") && rel.contains("absolute IC50"),
                "relative 4PL ({scope:?}/{fmt:?}) missing relative vs. absolute EC50 wording:\n{rel}"
            );

            let abs = generate_methods_report_with_scope(doc, &SheetId::new("res-abs"), fmt, scope).unwrap();
            assert_clean_room_prose(&abs);
            assert!(
                abs.contains("absolute IC50") && abs.contains("Control0") && abs.contains("Control100") && abs.contains("relative IC50"),
                "absolute 4PL ({scope:?}/{fmt:?}) missing absolute vs. relative IC50 wording:\n{abs}"
            );

            let elim = generate_methods_report_with_scope(doc, &SheetId::new("res-rout-elim"), fmt, scope).unwrap();
            assert_clean_room_prose(&elim);
            assert!(
                elim.contains("post-selection standard errors and confidence intervals")
                    && elim.contains("may understate uncertainty")
                    && elim.contains("selected from the same residuals"),
                "ROUT eliminate ({scope:?}/{fmt:?}) missing post-selection caveat:\n{elim}"
            );

            for id in ["res-rout-count", "res-rout-clean"] {
                let text = generate_methods_report_with_scope(doc, &SheetId::new(id), fmt, scope).unwrap();
                assert!(
                    !text.contains("may understate uncertainty"),
                    "{id} ({scope:?}/{fmt:?}) must not emit ROUT post-selection caveat when 0 excluded:\n{text}"
                );
            }
        }
    }
}
