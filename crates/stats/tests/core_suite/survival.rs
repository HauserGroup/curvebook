//! Kaplan-Meier, log-rank, Gehan-Breslow-Wilcoxon, Brookmeyer-Crowley, Mantel-Haenszel/Peto HR,
//! excluded-group reduction, and Cox proportional-hazards regression tests.

use crate::common::{
    assert_close, assert_close as assert_approx, assert_diagnostics_only, cell_ci_finite, cell_num, cell_p, mv_cells_sheet, mv_num_sheet, obs,
    run_kind, run_kind_sel, scalar, scalar_ds as scalar_value, scalar_opt, survival_sheet, tab_by_id,
};
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, ChecklistStatus, CiBound, ConfidenceLevel, CoxTieMethod, DataSheet, MultiplicityMethod, MultiplicitySpec,
    ResultCell, ResultSheet, ResultTabKind, SheetId, SurvivalAnalysisSpec, SurvivalObservation, SurvivalStatus, SurvivalTable, TableArchetype,
    VariableRole,
};
use curvebook_math::SafeClamp;
use curvebook_stats::multiplicity::{adjust_holm_sidak, adjust_sidak};
use curvebook_stats::survival::{
    CoxSubject, compare_survival_curves, cox_ph_regression, kaplan_meier_curve, log_rank_trend_test, two_cohort_hazard_ratio,
};
use curvebook_stats::{StatsError, run_analysis};
use curvebook_testkit::{assert_approx_eq, assert_rel_close};

pub(crate) fn cox_kind(time: usize, status: usize, preds: Vec<usize>, refs: Vec<(usize, String)>, tie: CoxTieMethod) -> AnalysisKind {
    AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards {
        time_column: time,
        status_column: status,
        predictor_columns: preds,
        reference_levels: refs,
        tie_method: tie,
        formula: None,
        covariate_profiles: Vec::new(),
        nested_comparison: None,
        emit_cox_snell_residuals: false,
        ci_method: Default::default(),
        event_code: None,
        censored_code: None,
        treat_other_as: Default::default(),
    })
}
#[test]
fn audit_19_20_survival_rank_df_censored_status_times_and_pairwise() {
    // 1. Covariance rank df drops zero-expected cohorts regardless of position (#19).
    let (c0, c1, c2) = (
        obs(&[(1.0, false), (2.0, false), (2.5, false)]),
        obs(&[(4.0, true), (6.0, true), (9.0, false), (12.0, true)]),
        obs(&[(5.0, false), (7.0, true), (10.0, true), (14.0, false)]),
    );
    for gehan in [false, true] {
        let r2 = compare_survival_curves(&[&c1, &c2], gehan).unwrap();
        for group in [[c0.as_slice(), c1.as_slice(), c2.as_slice()], [c1.as_slice(), c0.as_slice(), c2.as_slice()]] {
            let r3 = compare_survival_curves(&group, gehan).unwrap();
            assert_close(r3.df, 1.0, 1e-12, "rank df");
            assert_close(r3.chi_square, r2.chi_square, 1e-12, "chi2");
            assert_close(r3.p_value, r2.p_value, 1e-12, "P");
        }
    }

    // 2. All-censored comparisons report unavailable and are excluded from Bonferroni family (#20).
    let (a, b, c) = (obs(&[(1.0, false), (2.0, false)]), obs(&[(3.0, false), (4.0, false)]), obs(&[(5.0, false), (6.0, false)]));
    for res in [
        compare_survival_curves(&[&a, &b], false).unwrap(),
        compare_survival_curves(&[&a, &b], true).unwrap(),
        log_rank_trend_test(&[&a, &b, &c]).unwrap(),
    ] {
        assert!(res.chi_square.is_nan() && res.df.is_nan() && res.p_value.is_nan());
    }
    let sh0 = survival_sheet(
        "s0",
        &[
            ("CensA", &[(1.0, false), (2.0, false), (2.5, false)]),
            ("CensB", &[(3.0, false), (4.0, false), (4.5, false)]),
            ("EvC", &[(2.0, true), (5.0, true), (7.0, false)]),
        ],
    );
    let km = |mult: MultiplicitySpec, trend: bool| {
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
            log_rank_mantel_cox: true,
            gehan_breslow_wilcoxon: !trend,
            trend_test: trend,
            asymmetrical_greenwood_ci: true,
            multiplicity: mult,
            mv_time_column: None,
            mv_status_column: None,
            mv_group_column: None,
            event_code: None,
            censored_code: None,
            treat_other_as: Default::default(),
            ratio_median_ci: false,
            mv_status_columns: Vec::new(),
            mv_group_columns: Vec::new(),
            compute_rmst: false,
            rmst_horizon: None,
        })
    };
    let r01 = run_kind_sel(&sh0, km(MultiplicitySpec::default(), false), vec![0, 1]).unwrap();
    assert!(scalar_opt(&r01, "Log-rank chi-square", None).is_none());
    assert!(tab_by_id(&r01, "curve-comparison").rows.iter().all(|r| r.iter().all(|c| matches!(c, ResultCell::Empty))));
    let r_all = run_kind(
        &sh0,
        km(
            MultiplicitySpec {
                method: MultiplicityMethod::Bonferroni,
                threshold: 0.05,
                report_confidence_intervals: true,
                control_column: None,
                selected_pairs: None,
            },
            true,
        ),
    )
    .unwrap();
    let pw = tab_by_id(&r_all, "survival-pairwise");
    assert!(matches!(pw.rows[0][0], ResultCell::Empty) && r_all.pairwise_comparisons.len() == 2);
    assert_close(cell_p(&pw.rows[1][2]), (2.0 * cell_p(&pw.rows[1][1])).min(1.0), 1e-12, "Bonferroni m=2");

    // 3. KM rejects NaN/Inf/negative times (RV-31); Cox & MV KM enforce strict {0, 1} status (R1-S02-09).
    for bad_t in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -1e-9, -5.0] {
        let bad_obs = obs(&[(2.0, true), (bad_t, false), (6.0, true)]);
        assert!(matches!(
            kaplan_meier_curve("C", &bad_obs, true, ConfidenceLevel::DEFAULT_95),
            Err(StatsError::InvalidParameter { name: "survival_time", .. })
        ));
    }
    for bad_st in [2.0, -1.0, 0.5] {
        let sh = mv_num_sheet("mvs", &[("T", &[5.0, 10.0, 15.0, 20.0]), ("S", &[0.0, bad_st, 1.0, 0.0]), ("D", &[1.0, 2.0, 3.0, 4.0])]);
        assert!(
            matches!(run_kind(&sh, cox_kind(0, 1, vec![2], vec![], CoxTieMethod::Efron)), Err(StatsError::InvalidParameter { name: "survival_status", value }) if (value - bad_st).abs() < 1e-12)
        );
        let mv_km = AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
            log_rank_mantel_cox: true,
            gehan_breslow_wilcoxon: false,
            trend_test: false,
            asymmetrical_greenwood_ci: true,
            multiplicity: MultiplicitySpec::default(),
            mv_time_column: Some(0),
            mv_status_column: Some(1),
            mv_group_column: None,
            event_code: None,
            censored_code: None,
            treat_other_as: Default::default(),
            ratio_median_ci: false,
            mv_status_columns: Vec::new(),
            mv_group_columns: Vec::new(),
            compute_rmst: false,
            rmst_horizon: None,
        });
        assert!(
            matches!(run_kind(&sh, mv_km), Err(StatsError::InvalidParameter { name: "survival_status", value }) if (value - bad_st).abs() < 1e-12)
        );
    }

    // 4. 4-cohort pairwise log-rank Sidak, Dunnett control-only, & ANOVA fallback footnotes (RV-67).
    let cohorts: [(&str, &[(f64, bool)]); 4] = [
        ("Control", &[(2.0, true), (3.0, true), (4.0, true), (5.0, true), (6.0, true), (8.0, false)]),
        ("Low", &[(4.0, true), (6.0, true), (7.0, true), (9.0, true), (11.0, false), (12.0, true)]),
        ("Mid", &[(7.0, true), (9.0, true), (12.0, true), (14.0, false), (15.0, true), (18.0, false)]),
        ("High", &[(11.0, true), (14.0, false), (16.0, true), (19.0, false), (22.0, true), (25.0, false)]),
    ];
    let obs4: Vec<_> = cohorts.iter().map(|(_, p)| obs(p)).collect();
    let mut raw_p = Vec::new();
    for i in 0..4 {
        for j in (i + 1)..4 {
            raw_p.push(compare_survival_curves(&[&obs4[i], &obs4[j]], false).unwrap().p_value);
        }
    }
    let (exp_s, exp_hs) = (adjust_sidak(&raw_p), adjust_holm_sidak(&raw_p));
    assert!(exp_s.iter().zip(&exp_hs).any(|(x, y)| (x - y).abs() > 1e-4));
    let sh4 = survival_sheet("rv67", &cohorts);
    let r_s = run_kind(
        &sh4,
        km(
            MultiplicitySpec {
                method: MultiplicityMethod::Sidak,
                threshold: 0.05,
                report_confidence_intervals: true,
                control_column: None,
                selected_pairs: None,
            },
            false,
        ),
    )
    .unwrap();
    for (rec, &ep) in r_s.pairwise_comparisons.iter().zip(&exp_s) {
        assert_close(rec.raw_p_or_q, ep, 1e-12, "Sidak pairwise");
    }
    let r_d = run_kind(
        &sh4,
        km(
            MultiplicitySpec {
                method: MultiplicityMethod::Dunnett { control_column: 0 },
                threshold: 0.05,
                report_confidence_intervals: true,
                control_column: None,
                selected_pairs: None,
            },
            false,
        ),
    )
    .unwrap();
    assert_eq!(r_d.pairwise_comparisons.len(), 3);
    assert!(tab_by_id(&r_d, "survival-pairwise").footnotes.iter().any(|f| f.contains("Dunnett") && f.contains("Bonferroni")));
    assert!(matches!(
        run_kind(
            &sh4,
            km(
                MultiplicitySpec {
                    method: MultiplicityMethod::Dunnett { control_column: 9 },
                    threshold: 0.05,
                    report_confidence_intervals: true,
                    control_column: None,
                    selected_pairs: None
                },
                false
            )
        ),
        Err(StatsError::InvalidParameter { name: "control_column", .. })
    ));
    for (m, name) in [(MultiplicityMethod::TukeyHsd, "Tukey-Kramer"), (MultiplicityMethod::GamesHowell, "Games-Howell")] {
        let rf = run_kind(
            &sh4,
            km(MultiplicitySpec { method: m, threshold: 0.05, report_confidence_intervals: true, control_column: None, selected_pairs: None }, false),
        )
        .unwrap();
        assert!(tab_by_id(&rf, "survival-pairwise").footnotes.iter().any(|f| f.contains(name) && f.contains("Bonferroni")));
    }
}
#[test]
fn audit_16_cox_concordance_separation_schoenfeld_time_and_complete_case() {
    let conf = ConfidenceLevel::DEFAULT_95;

    // 1. Zero comparable pairs -> concordance None & scalar omitted (#16).
    let same_t: Vec<_> = (0..4).map(|i| CoxSubject { time: 10.0, event: true, x: vec![i as f64] }).collect();
    let fit0 = cox_ph_regression(&same_t, &["Dose".into()], CoxTieMethod::Breslow, conf).unwrap();
    assert_eq!((fit0.comparable_pairs, fit0.concordance), (0, None));
    let sh0 = mv_num_sheet("c0", &[("T", &[10.0; 4]), ("S", &[1.0; 4]), ("D", &[0.0, 1.0, 2.0, 3.0])]);
    let r0 = run_kind(&sh0, cox_kind(0, 1, vec![2], vec![], CoxTieMethod::Breslow)).unwrap();
    assert!(scalar_opt(&r0, "Concordance (C-index)", None).is_none());
    assert_approx_eq(scalar(&r0, "Comparable pairs"), 0.0, 1e-12, 1e-12, "0 pairs");
    assert!(matches!(tab_by_id(&r0, "cox-ph").kind, ResultTabKind::ParametersAndConfidenceIntervals));

    // 2. Monotone separation & collinearity -> converged=false, NaN SE/CI, Empty/Open cells (R1-S02-05).
    let sep: Vec<_> = (1..=6).map(|i| CoxSubject { time: i as f64, event: i <= 3, x: vec![(7 - i) as f64] }).collect();
    let fs = cox_ph_regression(&sep, &["X".into()], CoxTieMethod::Breslow, conf).unwrap();
    assert!(!fs.converged && fs.covariates[0].se.is_nan() && fs.covariates[0].hr_ci.0.is_nan() && fs.likelihood_ratio_p.is_finite());
    let col_s: Vec<_> = [(1.0, true, 1.0), (2.0, false, 2.0), (3.0, true, 4.0), (4.0, true, 1.5), (5.0, false, 3.0), (6.0, true, 0.5)]
        .into_iter()
        .map(|(t, e, x)| CoxSubject { time: t, event: e, x: vec![x, 2.0 * x] })
        .collect();
    let fc = cox_ph_regression(&col_s, &["X1".into(), "X2".into()], CoxTieMethod::Efron, conf).unwrap();
    assert!(!fc.converged && fc.covariates.iter().all(|c| c.se.is_nan()));
    let sh_sep = mv_num_sheet(
        "csep",
        &[("T", &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0]), ("S", &[1.0, 1.0, 1.0, 0.0, 0.0, 0.0]), ("X", &[6.0, 5.0, 4.0, 3.0, 2.0, 1.0])],
    );
    let r_sep = run_kind(&sh_sep, cox_kind(0, 1, vec![2], vec![], CoxTieMethod::Breslow)).unwrap();
    assert_eq!(scalar_opt(&r_sep, "Converged", None), Some(0.0));
    let ct = tab_by_id(&r_sep, "cox-ph");
    assert!(
        matches!(ct.rows[0][1], ResultCell::Empty)
            && matches!(ct.rows[0][5], ResultCell::ConfidenceInterval { lower: CiBound::Open, upper: CiBound::Open })
    );

    // 3. Schoenfeld PH non-estimable when events < 3 or all events tied (RV-32) + time == 0 ok / < 0 err (FA-SEC06-11).
    let two_ev = vec![
        CoxSubject { time: 2.0, event: true, x: vec![0.6] },
        CoxSubject { time: 4.0, event: false, x: vec![1.5] },
        CoxSubject { time: 6.0, event: true, x: vec![0.1] },
        CoxSubject { time: 9.0, event: false, x: vec![-0.8] },
        CoxSubject { time: 11.0, event: false, x: vec![0.9] },
        CoxSubject { time: 14.0, event: false, x: vec![-0.3] },
    ];
    let c2 = cox_ph_regression(&two_ev, &["x".into()], CoxTieMethod::Efron, conf).unwrap();
    assert!(c2.converged && c2.global_schoenfeld_p.is_nan() && c2.covariates[0].schoenfeld_p.is_nan());
    let sh2 = mv_num_sheet(
        "c2ev",
        &[("T", &[2.0, 4.0, 6.0, 9.0, 11.0, 14.0]), ("S", &[1.0, 0.0, 1.0, 0.0, 0.0, 0.0]), ("X", &[0.6, 1.5, 0.1, -0.8, 0.9, -0.3])],
    );
    let r2 = run_kind(&sh2, cox_kind(0, 1, vec![2], vec![], CoxTieMethod::Efron)).unwrap();
    assert!(scalar_opt(&r2, "Global Schoenfeld P", None).is_none() && tab_by_id(&r2, "cox-ph").rows[0][6] == ResultCell::Empty);
    assert!(r2.checklist.iter().any(|c| c.assumption.contains("Schoenfeld") && c.status == ChecklistStatus::Warn));
    let tied3: Vec<_> = [(5.0, true, 0.8), (5.0, true, -0.3), (5.0, true, 0.2), (10.0, false, 1.4), (12.0, false, -1.1), (15.0, false, 0.1)]
        .into_iter()
        .map(|(t, e, x)| CoxSubject { time: t, event: e, x: vec![x] })
        .collect();
    assert!(cox_ph_regression(&tied3, &["x".into()], CoxTieMethod::Efron, conf).unwrap().global_schoenfeld_p.is_nan());

    let mut t0 = vec![
        CoxSubject { time: 0.0, event: false, x: vec![0.5] },
        CoxSubject { time: 2.0, event: true, x: vec![1.0] },
        CoxSubject { time: 4.0, event: true, x: vec![2.0] },
        CoxSubject { time: 6.0, event: false, x: vec![0.2] },
        CoxSubject { time: 8.0, event: true, x: vec![1.8] },
    ];
    assert!(cox_ph_regression(&t0, &["X".into()], CoxTieMethod::Breslow, conf).is_ok());
    t0[0].time = -1.0;
    assert!(matches!(
        cox_ph_regression(&t0, &["X".into()], CoxTieMethod::Breslow, conf),
        Err(StatsError::InvalidParameter { name: "cox_subject", .. })
    ));

    // 4. Categorical complete-case filtering R oracle & finite curve overlays (R2-S02-14).
    let t_cox = [4.0, 6.0, 8.0, 10.0, 12.0, 14.0, 16.0, 18.0, 20.0, 22.0, 5.0, 7.0];
    let e_cox = [1.0, 0.0, 1.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0, 1.0, 1.0, 0.0];
    let g_cox: Vec<Cell> = ["A", "A", "A", "B", "B", "B", "A", "B", "A", "B", "C", "C"].into_iter().map(Cell::text).collect();
    let x_cox: Vec<Cell> = [Some(1.2), Some(2.1), Some(0.8), Some(3.0), Some(2.5), Some(1.8), Some(0.9), Some(3.4), Some(1.1), Some(2.9), None, None]
        .into_iter()
        .map(|v| v.map_or_else(Cell::empty, Cell::number))
        .collect();
    let t_cells: Vec<Cell> = t_cox.into_iter().map(Cell::number).collect();
    let e_cells: Vec<Cell> = e_cox.into_iter().map(Cell::number).collect();
    let sh_cc = mv_cells_sheet(
        "cox-cc",
        &[("Time", None, &t_cells), ("Event", None, &e_cells), ("Arm", Some(VariableRole::Categorical), &g_cox), ("X", None, &x_cox)],
    );
    let r_cc = run_kind(&sh_cc, cox_kind(0, 1, vec![2, 3], vec![(2, "A".into())], CoxTieMethod::Efron)).unwrap();
    let ph = tab_by_id(&r_cc, "cox-ph");
    assert_eq!(ph.row_labels, vec!["Arm[B vs A]", "X"]);
    // oracle: R 4.6.1 survival::coxph(Surv(t, e) ~ droplevels(g) + x, ties = "efron") coefs and SEs
    assert_close(cell_num(&ph.rows[0][0]), 1.105_599_189_738_33, 1e-7, "Cox coef Arm");
    assert_close(cell_num(&ph.rows[0][1]), 1.922_725_378_395_87, 1e-7, "Cox SE Arm");
    assert_close(cell_num(&ph.rows[1][0]), -1.319_374_615_050_9, 1e-7, "Cox coef X");
    // oracle: R 4.6.1 survival::coxph(Surv(t, e) ~ droplevels(g) + x, ties = "efron") SE(X) and AIC
    assert_close(cell_num(&ph.rows[1][1]), 1.186_728_572_958_91, 1e-7, "Cox SE X");
    assert_close(scalar(&r_cc, "AIC"), 21.294_461_191_473_5, 1e-7, "Cox AIC");
    assert!(r_cc.fitted_curves.iter().all(|c| c.points.iter().all(|p| p.y.is_finite() && (0.0..=1.0).contains(&p.y))));
}
#[test]
fn audit_aud05_survival_cox_ties_multiscale_signed_zero_and_design_guards() {
    let conf = ConfidenceLevel::DEFAULT_95;

    // AUD-05-07 (Harrell 1982): Covariate-symmetric Cox Harrell C-index tie tolerance (220.5/354, not 270.5/354).
    let mut sym_rows: Vec<(f64, bool, [f64; 2])> =
        vec![(0.5, true, [2.0, 2.0]), (0.6, true, [2.0, 2.0]), (0.7, true, [2.0, 2.0]), (11.5, false, [2.0, 2.0])];
    for t in 1..=5 {
        sym_rows.extend([(t as f64, true, [0.1, 0.2]), (t as f64, true, [0.2, 0.1])]);
    }
    for t in 6..=10 {
        sym_rows.extend([(t as f64, t < 10, [0.3, 0.0]), (t as f64, t < 10, [0.0, 0.3])]);
    }
    sym_rows.extend([(0.8, true, [0.0, 0.0]), (11.0, false, [0.0, 0.0]), (12.0, false, [0.0, 0.0]), (13.0, false, [0.0, 0.0])]);
    let sym: Vec<_> = sym_rows.iter().map(|&(t, e, x)| CoxSubject { time: t, event: e, x: x.to_vec() }).collect();
    let sym_sw: Vec<_> = sym_rows.iter().map(|&(t, e, x)| CoxSubject { time: t, event: e, x: vec![x[1], x[0]] }).collect();
    let r_sym = cox_ph_regression(&sym, &["x1".into(), "x2".into()], CoxTieMethod::Breslow, conf).unwrap();
    let r_sw = cox_ph_regression(&sym_sw, &["x2".into(), "x1".into()], CoxTieMethod::Breslow, conf).unwrap();
    assert!(r_sym.converged && r_sym.covariates[0].beta > 0.1);
    assert_close(r_sym.covariates[0].beta, r_sym.covariates[1].beta, 1e-12, "sym beta0 == beta1");
    assert_close(r_sym.concordance.unwrap(), 220.5 / 354.0, 1e-12, "exact tied Harrell C-index");
    assert_close(r_sym.concordance.unwrap(), r_sw.concordance.unwrap(), 1e-12, "Harrell C-index swap symmetry");

    // AUD-05-29 (Cox 1972): Separation respects tie method (Breslow/Efron finite interior MLE; Exact monotone separation).
    let tie_sub: Vec<_> = [(1.0, true, 2.0), (1.0, true, 1.0), (2.0, false, 1.0), (2.0, false, 0.0), (2.0, false, 0.0)]
        .into_iter()
        .map(|(time, event, x)| CoxSubject { time, event, x: vec![x] })
        .collect();
    for (tie, exp_b) in [(CoxTieMethod::Breslow, 1.289_9), (CoxTieMethod::Efron, 1.490_4)] {
        let r = cox_ph_regression(&tie_sub, &["X".into()], tie, conf).unwrap();
        assert!(r.converged && r.covariates[0].se.is_finite() && r.covariates[0].se > 0.0);
        assert_close(r.covariates[0].beta, exp_b, 5e-3, "tied Cox beta");
    }
    assert!(!cox_ph_regression(&tie_sub, &["X".into()], CoxTieMethod::Exact, conf).unwrap().converged);

    // AUD-05-31: Cox Exact ties DoS budget cap.
    let big_sub: Vec<_> = (0..2_000)
        .map(|i| CoxSubject { time: if i < 1_000 { 1.0 } else { 2.0 }, event: i < 1_000, x: (0..20).map(|j| ((i + j) % 7) as f64).collect() })
        .collect();
    let names20: Vec<String> = (0..20).map(|j| format!("X{j}")).collect();
    assert!(matches!(
        cox_ph_regression(&big_sub, &names20, CoxTieMethod::Exact, conf),
        Err(StatsError::InvalidParameter { name: "cox_exact_ties_budget", .. })
    ));

    // AUD-05-33: Cox multi-scale covariate standardization (Age vs molar 1e-8 Conc).
    let (ev, age, conc) = (
        [true, true, true, true, false, true, false, true, false, false],
        [40.0, 55.0, 45.0, 65.0, 50.0, 70.0, 35.0, 60.0, 42.0, 48.0],
        [1.0, 4.0, 2.0, 3.0, 5.0, 2.5, 4.5, 1.5, 3.5, 6.0],
    );
    let sc = 1e-8_f64;
    let s_u: Vec<_> = (0..10).map(|i| CoxSubject { time: (i + 1) as f64, event: ev[i], x: vec![age[i], conc[i]] }).collect();
    let s_m: Vec<_> = (0..10).map(|i| CoxSubject { time: (i + 1) as f64, event: ev[i], x: vec![age[i], conc[i] * sc] }).collect();
    let (ru, rm) = (
        cox_ph_regression(&s_u, &["Age".into(), "Conc".into()], CoxTieMethod::Efron, conf).unwrap(),
        cox_ph_regression(&s_m, &["Age".into(), "Conc".into()], CoxTieMethod::Efron, conf).unwrap(),
    );
    assert!(rm.converged);
    assert_close(rm.covariates[0].beta, ru.covariates[0].beta, 1e-8, "Age beta");
    assert_close(rm.covariates[0].se, ru.covariates[0].se, 1e-8, "Age SE");
    assert_rel_close(rm.covariates[1].beta * sc, ru.covariates[1].beta, 1e-8, "Molar beta");
    assert_rel_close(rm.covariates[1].se * sc, ru.covariates[1].se, 1e-8, "Molar SE");

    // AUD-05-45: Signed -0.0 time normalization in KM & Cox PH.
    let km_z = kaplan_meier_curve("z", &obs(&[(-0.0, false), (0.0, true), (1.0, true)]), true, conf).unwrap();
    assert_eq!((km_z.steps.len(), km_z.steps[0].n_events, km_z.steps[0].n_censored), (2, 1, 1));
    let mk_z = |t0: f64| {
        [(t0, false, 0.0), (0.0, true, 1.0), (1.0, true, 0.0), (2.0, false, 1.0)]
            .into_iter()
            .map(|(time, event, x)| CoxSubject { time, event, x: vec![x] })
            .collect::<Vec<_>>()
    };
    let (cn, cp) = (
        cox_ph_regression(&mk_z(-0.0), &["X".into()], CoxTieMethod::Breslow, conf).unwrap(),
        cox_ph_regression(&mk_z(0.0), &["X".into()], CoxTieMethod::Breslow, conf).unwrap(),
    );
    assert_close(cn.log_lik_null, cp.log_lik_null, 1e-12, "Cox -0.0 ll_null");
    assert_close(cn.log_lik_model, cp.log_lik_model, 1e-12, "Cox -0.0 ll_model");

    // AUD-05-53: MV Cox design validation & single-level categorical rejection.
    let sh_cox = mv_cells_sheet(
        "mv-cox",
        &[
            ("Time", Some(VariableRole::Continuous), &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0].map(Cell::number)),
            ("Status", Some(VariableRole::Continuous), &[1.0, 0.0, 1.0, 1.0, 0.0, 1.0].map(Cell::number)),
            ("Age", Some(VariableRole::Continuous), &[40.0, 50.0, 60.0, 45.0, 55.0, 65.0].map(Cell::number)),
            ("Sex", Some(VariableRole::Categorical), &["F", "F", "F", "F", "F", "F"].map(Cell::text)),
        ],
    );
    assert!(matches!(
        run_kind(&sh_cox, cox_kind(0, 0, vec![2], vec![], CoxTieMethod::Efron)),
        Err(StatsError::InvalidParameter { name: "status_column", .. })
    ));
    for bad_p in [vec![0, 2], vec![2, 2]] {
        assert!(matches!(
            run_kind(&sh_cox, cox_kind(0, 1, bad_p, vec![], CoxTieMethod::Efron)),
            Err(StatsError::InvalidParameter { name: "predictor_columns", .. })
        ));
    }
    assert!(matches!(run_kind(&sh_cox, cox_kind(0, 1, vec![2, 3], vec![], CoxTieMethod::Efron)), Err(StatsError::ZeroVariance { .. })));
}
const EXCLUSION_TOL: f64 = 1e-12;
const ARM_A: [(f64, bool); 6] = [(1.5, true), (3.0, true), (4.0, false), (6.5, true), (9.0, true), (12.0, false)];
const ARM_B: [(f64, bool); 6] = [(2.0, false), (5.0, true), (7.5, true), (10.0, false), (13.0, true), (16.0, false)];
const ARM_C: [(f64, bool); 4] = [(0.5, true), (2.5, true), (3.5, true), (8.0, false)];
#[derive(Clone, Copy)]
enum ArmC {
    Absent,
    Present,
    AllExcluded,
    Blank,
}
fn exclusion_sheet(arm_c: ArmC) -> DataSheet {
    let with_c = !matches!(arm_c, ArmC::Absent);
    let mut t = SurvivalTable::new(if with_c { 3 } else { 2 }, ARM_A.len() + ARM_C.len() + ARM_B.len()).unwrap();
    let mut r = 0;
    for &(time, ev) in &ARM_A {
        (t.times[r], t.cohorts[0].cells[r][0]) = (Cell::number(time), Cell::number(if ev { 1.0 } else { 0.0 }));
        r += 1;
    }
    for &(time, ev) in &ARM_C {
        let s = if ev { 1.0 } else { 0.0 };
        match arm_c {
            ArmC::Present => (t.times[r], t.cohorts[2].cells[r][0]) = (Cell::number(time), Cell::number(s)),
            ArmC::AllExcluded => (t.times[r], t.cohorts[2].cells[r][0]) = (Cell::number(time), Cell::excluded_number(s)),
            ArmC::Blank | ArmC::Absent => {}
        }
        r += 1;
    }
    for &(time, ev) in &ARM_B {
        (t.times[r], t.cohorts[1].cells[r][0]) = (Cell::number(time), Cell::number(if ev { 1.0 } else { 0.0 }));
        r += 1;
    }
    t.cohorts[0].title = "Arm A".into();
    t.cohorts[1].title = "Arm B".into();
    if with_c {
        t.cohorts[2].title = "Arm C".into();
    }
    DataSheet::new(SheetId::new("km-excl"), "KM exclusion", TableArchetype::Survival(t)).unwrap()
}
fn km_kind() -> AnalysisKind {
    AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
        log_rank_mantel_cox: true,
        gehan_breslow_wilcoxon: true,
        trend_test: true,
        asymmetrical_greenwood_ci: false,
        multiplicity: MultiplicitySpec::default(),
        mv_time_column: None,
        mv_status_column: None,
        mv_group_column: None,
        event_code: None,
        censored_code: None,
        treat_other_as: Default::default(),
        ratio_median_ci: false,
        mv_status_columns: Vec::new(),
        mv_group_columns: Vec::new(),
        compute_rmst: false,
        rmst_horizon: None,
    })
}
fn assert_two_arm_equivalent(reduced: &ResultSheet, two_arm: &ResultSheet, label: &str) {
    for key in [
        "Log-rank chi-square",
        "Log-rank P value",
        "Gehan-Breslow-Wilcoxon chi-square",
        "Gehan-Breslow-Wilcoxon P",
        "Hazard ratio (log-rank)",
        "Hazard ratio (Mantel-Haenszel)",
        "Hazard ratio (Peto one-step)",
    ] {
        let (a, b) = (scalar(reduced, key), scalar(two_arm, key));
        assert!((a - b).abs() <= EXCLUSION_TOL, "{label}: {key} reduced={a} two-arm={b}");
    }
    assert_eq!(tab_by_id(reduced, "km-summary").row_labels, vec!["Arm A", "Arm B"]);
    assert!(reduced.tabs.iter().all(|t| t.id != "survival-pairwise"));
    let (hr_red, hr_two) = (tab_by_id(reduced, "hazard-ratio"), tab_by_id(two_arm, "hazard-ratio"));
    assert_eq!((hr_red.kind, &hr_red.rows), (ResultTabKind::ParametersAndConfidenceIntervals, &hr_two.rows));
    assert_eq!(tab_by_id(reduced, "curve-comparison").rows.len(), 2);
    assert_eq!(reduced.fitted_curves.len(), 2);
    let mut idx: Vec<usize> = reduced.fitted_curves.iter().map(|c| c.data_set_index).collect();
    idx.sort_unstable();
    assert_eq!(idx, vec![0, 1]);
}
#[test]
fn fully_excluded_arm_reduces_to_two_arm_comparison() {
    let (two_arm, reduced) =
        (run_kind(&exclusion_sheet(ArmC::Absent), km_kind()).unwrap(), run_kind(&exclusion_sheet(ArmC::AllExcluded), km_kind()).unwrap());
    assert_two_arm_equivalent(&reduced, &two_arm, "all excluded");

    let hr = two_cohort_hazard_ratio(&obs(&ARM_A), &obs(&ARM_B), ConfidenceLevel::new(95.0).unwrap()).unwrap();
    assert!((scalar(&reduced, "Hazard ratio (Mantel-Haenszel)") - hr.mantel_haenszel_hr).abs() <= EXCLUSION_TOL);
    assert!((scalar(&reduced, "Hazard ratio (log-rank)") - hr.log_rank_hr).abs() <= EXCLUSION_TOL);

    let note = reduced.checklist.iter().find(|c| c.assumption == "Groups without data").unwrap();
    assert!(note.status == ChecklistStatus::Info && note.explanation.contains("Arm C"));
    assert!(reduced.tabs.first().unwrap().footnotes.iter().any(|f| f.contains("Arm C")));
    assert!(two_arm.checklist.iter().all(|c| c.assumption != "Groups without data"));
}
#[test]
fn blank_arm_and_spacer_rows_reduce_to_two_arm_comparison() {
    let (two_arm, reduced) =
        (run_kind(&exclusion_sheet(ArmC::Absent), km_kind()).unwrap(), run_kind(&exclusion_sheet(ArmC::Blank), km_kind()).unwrap());
    assert_two_arm_equivalent(&reduced, &two_arm, "blank arm");
    assert_eq!(tab_by_id(&reduced, "number-at-risk").rows, tab_by_id(&two_arm, "number-at-risk").rows);
}
#[test]
fn three_arm_table_still_runs_three_arm_comparison() {
    let rs = run_kind(&exclusion_sheet(ArmC::Present), km_kind()).unwrap();
    assert!(rs.tabs.iter().any(|t| t.id == "survival-pairwise") && rs.fitted_curves.len() == 3);
    assert!(rs.checklist.iter().all(|c| c.assumption != "Groups without data"));
}
#[test]
fn single_remaining_arm_reports_curve_without_comparison() {
    let mut s = exclusion_sheet(ArmC::AllExcluded);
    let TableArchetype::Survival(t) = &mut s.archetype else { panic!("survival sheet") };
    for row in &mut t.cohorts[1].cells {
        if let Some(c) = row.first_mut() {
            c.excluded = true;
        }
    }
    let rs = run_kind(&s, km_kind()).unwrap();
    assert!(rs.fitted_curves.len() == 1 && rs.tabs.iter().all(|t| t.id != "curve-comparison"));
    let note = rs.checklist.iter().find(|c| c.assumption == "Groups without data").unwrap();
    assert!(note.explanation.contains("Arm B") && note.explanation.contains("Arm C"));
}
#[test]
fn every_arm_without_data_is_empty_input() {
    let mut s = exclusion_sheet(ArmC::AllExcluded);
    let TableArchetype::Survival(t) = &mut s.archetype else { panic!("survival sheet") };
    for cohort in &mut t.cohorts {
        for row in &mut cohort.cells {
            if let Some(c) = row.first_mut() {
                c.excluded = true;
            }
        }
    }
    assert!(matches!(run_kind(&s, km_kind()), Err(StatsError::EmptyInput)));
}
#[test]
fn two_arm_emits_hazard_ratio_tab_with_95ci() {
    let rs = run_kind(&exclusion_sheet(ArmC::Absent), km_kind()).unwrap();
    let hr = two_cohort_hazard_ratio(&obs(&ARM_A), &obs(&ARM_B), ConfidenceLevel::new(95.0).unwrap()).unwrap();
    let hr_tab = tab_by_id(&rs, "hazard-ratio");
    assert_eq!(hr_tab.kind, ResultTabKind::ParametersAndConfidenceIntervals);
    assert_eq!(hr_tab.column_headers, vec!["Hazard ratio", "95% CI"]);
    assert_eq!(hr_tab.row_labels, vec!["Log-rank", "Mantel-Haenszel", "Peto one-step"]);
    for (row_idx, (exp_hr, exp_ci)) in [
        (hr.log_rank_hr, hr.log_rank_ci.unwrap()),
        (hr.mantel_haenszel_hr, hr.mantel_haenszel_ci.unwrap()),
        (hr.peto_one_step_hr, hr.peto_one_step_ci.unwrap()),
    ]
    .into_iter()
    .enumerate()
    {
        assert!((cell_num(&hr_tab.rows[row_idx][0]) - exp_hr).abs() <= EXCLUSION_TOL);
        let (lo, hi) = cell_ci_finite(&hr_tab.rows[row_idx][1]);
        assert!((lo - exp_ci.0).abs() <= EXCLUSION_TOL && (hi - exp_ci.1).abs() <= EXCLUSION_TOL);
    }
}
#[test]
fn hundred_percent_censored_arm_produces_flat_survival_and_valid_nar() {
    let mut t = SurvivalTable::new(2, 10).unwrap();
    (t.cohorts[0].title, t.cohorts[1].title) = ("Treated".into(), "All-Censored".into());
    for (r, &(time, st)) in [(1.0, 1.0), (4.0, 1.0), (8.0, 0.0), (10.0, 1.0)].iter().enumerate() {
        (t.times[r], t.cohorts[0].cells[r][0]) = (Cell::number(time), Cell::number(st));
    }
    for (i, &time) in [2.0, 5.0, 9.0, 14.0].iter().enumerate() {
        (t.times[6 + i], t.cohorts[1].cells[6 + i][0]) = (Cell::number(time), Cell::number(0.0));
    }
    let ds = DataSheet::new(SheetId::new("km-censored"), "All-censored arm", TableArchetype::Survival(t)).unwrap();
    let rs = run_kind(&ds, km_kind()).unwrap();

    let summary = tab_by_id(&rs, "km-summary");
    assert_eq!(summary.row_labels, vec!["Treated", "All-Censored"]);
    assert_eq!((cell_num(&summary.rows[1][1]), cell_num(&summary.rows[1][2]), &summary.rows[1][3]), (0.0, 4.0, &ResultCell::Empty));

    let cens_curve = rs.fitted_curves.iter().find(|c| c.data_set_index == 1).unwrap();
    assert!(cens_curve.points.iter().all(|p| p.y.is_finite() && (p.y - 1.0).abs() <= EXCLUSION_TOL));
    assert!((cens_curve.points.last().unwrap().x - 14.0).abs() <= EXCLUSION_TOL);

    let cens_nar: Vec<_> =
        tab_by_id(&rs, "number-at-risk").rows.iter().filter(|row| matches!(&row[0], ResultCell::Text(s) if s == "All-Censored")).collect();
    assert_eq!(cens_nar.len(), 4);
    assert!((cell_num(&cens_nar[0][2]) - 4.0).abs() <= EXCLUSION_TOL && (cell_num(&cens_nar[3][2]) - 1.0).abs() <= EXCLUSION_TOL);
}
fn surv_obs(times: &[f64], events: &[bool]) -> Vec<SurvivalObservation> {
    times
        .iter()
        .zip(events.iter())
        .enumerate()
        .map(|(row, (&time, &ev))| SurvivalObservation { row, time, status: if ev { SurvivalStatus::Event } else { SurvivalStatus::Censored } })
        .collect()
}
fn surv_conf(percent: f64) -> ConfidenceLevel {
    ConfidenceLevel::new(percent).unwrap()
}
#[test]
fn r35_surv_oe_hr_genuine_mh_and_peto_oracles() {
    // D1 Provenance: R 4.5.2 (survival 3.8.3 survdiff) + closed-form Berry, Kitchin & Mock (1991)
    // and Greenland & Robins (1985) variance evaluation, 2026-11-16.
    // Dataset A (within-arm ties only, 95% CI):
    let a = surv_obs(&[2.0, 4.0, 6.0, 6.0, 8.0, 12.0, 15.0], &[true, true, true, false, true, true, false]);
    let b = surv_obs(&[3.0, 7.0, 9.0, 11.0, 14.0, 18.0, 22.0], &[true, false, true, true, false, true, false]);

    let hr_a = two_cohort_hazard_ratio(&a, &b, surv_conf(95.0)).unwrap();
    // oracle: R 4.6.1 survival::survdiff observed/expected HR (Dataset A, 95% CI)
    assert_approx_eq(hr_a.log_rank_hr, 2.148_656_482_559_67, 1e-11, 1e-11, "A OE HR");
    let lr_ci = hr_a.log_rank_ci.expect("A OE CI must be Some");
    // oracle: Berry, Kitchin & Mock (1991) log-rank OE 95% CI sqrt(1/Ea + 1/Eb) (verified in R 4.6.1)
    assert_approx_eq(lr_ci.0, 0.554_315_675_588_536, 1e-11, 1e-11, "A OE CI lo (sqrt(1/Ea+1/Eb))");
    assert_approx_eq(lr_ci.1, 8.328_692_265_727_42, 1e-11, 1e-11, "A OE CI hi (sqrt(1/Ea+1/Eb))");
    // oracle: Mantel-Haenszel stratified event-time rate ratio (Dataset A; verified in R 4.6.1)
    assert_approx_eq(hr_a.mantel_haenszel_hr, 2.563_844_375_963_02, 1e-11, 1e-11, "A genuine MH HR");
    let mh_ci = hr_a.mantel_haenszel_ci.expect("A MH GR CI must be Some");
    // oracle: Greenland & Robins (1985) Mantel-Haenszel rate-ratio 95% CI (verified in R 4.6.1)
    assert_approx_eq(mh_ci.0, 0.538_626_076_139_008, 1e-11, 1e-11, "A MH GR CI lo");
    assert_approx_eq(mh_ci.1, 12.203_824_276_901_1, 1e-11, 1e-11, "A MH GR CI hi");
    // oracle: Peto one-step HR exp((Oa - Ea) / V) from R 4.6.1 survival::survdiff (Dataset A)
    assert_approx_eq(hr_a.peto_one_step_hr, 2.436_952_630_793_2, 1e-11, 1e-11, "A Peto HR");
    let peto_ci = hr_a.peto_one_step_ci.expect("A Peto CI must be Some");
    // oracle: Peto one-step HR 95% CI exp((Oa - Ea) / V +/- z / sqrt(V)) (verified in R 4.6.1)
    assert_approx_eq(peto_ci.0, 0.587_292_184_703_270, 1e-11, 1e-11, "A Peto CI lo");
    assert_approx_eq(peto_ci.1, 10.112_067_348_095_993, 1e-11, 1e-11, "A Peto CI hi");

    // Reciprocal symmetry when cohorts are swapped: HR(B, A) == 1 / HR(A, B) and bounds invert.
    let hr_a_rev = two_cohort_hazard_ratio(&b, &a, surv_conf(95.0)).unwrap();
    assert_approx_eq(hr_a_rev.log_rank_hr, 1.0 / hr_a.log_rank_hr, 1e-12, 1e-12, "OE HR reciprocal");
    assert_approx_eq(hr_a_rev.mantel_haenszel_hr, 1.0 / hr_a.mantel_haenszel_hr, 1e-12, 1e-12, "MH HR reciprocal");
    assert_approx_eq(hr_a_rev.peto_one_step_hr, 1.0 / hr_a.peto_one_step_hr, 1e-12, 1e-12, "Peto HR reciprocal");
    let mh_ci_rev = hr_a_rev.mantel_haenszel_ci.unwrap();
    assert_approx_eq(mh_ci_rev.0, 1.0 / mh_ci.1, 1e-12, 1e-12, "MH CI lower reciprocal");
    assert_approx_eq(mh_ci_rev.1, 1.0 / mh_ci.0, 1e-12, 1e-12, "MH CI upper reciprocal");

    // Dataset B (cross-group event ties + censor ties, 90% CI):
    let b_a = surv_obs(&[2.0, 4.0, 4.0, 7.0, 10.0, 14.0], &[true, true, false, true, true, false]);
    let b_b = surv_obs(&[4.0, 6.0, 8.0, 10.0, 12.0, 16.0], &[true, true, false, true, false, true]);
    let hr_b = two_cohort_hazard_ratio(&b_a, &b_b, surv_conf(90.0)).unwrap();
    // oracle: R 4.6.1 survival::survdiff observed/expected HR (Dataset B, 90% CI)
    assert_approx_eq(hr_b.log_rank_hr, 1.655_458_562_345_08, 1e-11, 1e-11, "B OE HR (90%)");
    let b_lr_ci = hr_b.log_rank_ci.unwrap();
    // oracle: Berry, Kitchin & Mock (1991) log-rank OE 90% CI sqrt(1/Ea + 1/Eb) (verified in R 4.6.1)
    assert_approx_eq(b_lr_ci.0, 0.498_502_407_925_136, 1e-11, 1e-11, "B OE CI lo (90%)");
    assert_approx_eq(b_lr_ci.1, 5.497_552_284_748_864, 1e-11, 1e-11, "B OE CI hi (90%)");
    // oracle: Mantel-Haenszel stratified event-time rate ratio (Dataset B; verified in R 4.6.1)
    assert_approx_eq(hr_b.mantel_haenszel_hr, 1.803_010_298_389_226, 1e-11, 1e-11, "B genuine MH HR (90%)");
    let b_mh_ci = hr_b.mantel_haenszel_ci.unwrap();
    // oracle: Greenland & Robins (1985) Mantel-Haenszel rate-ratio 90% CI (verified in R 4.6.1)
    assert_approx_eq(b_mh_ci.0, 0.490_906_523_477_688, 1e-11, 1e-11, "B MH GR CI lo (90%)");
    assert_approx_eq(b_mh_ci.1, 6.622_128_614_360_038, 1e-11, 1e-11, "B MH GR CI hi (90%)");
    // oracle: Peto one-step HR exp((Oa - Ea) / V) from R 4.6.1 survival::survdiff (Dataset B)
    assert_approx_eq(hr_b.peto_one_step_hr, 1.902_149_719_257_808, 1e-11, 1e-11, "B Peto HR (90%)");
    let b_peto_ci = hr_b.peto_one_step_ci.unwrap();
    // oracle: Peto one-step HR 90% CI exp((Oa - Ea) / V +/- z / sqrt(V)) (verified in R 4.6.1)
    assert_approx_eq(b_peto_ci.0, 0.504_395_986_141_404, 1e-11, 1e-11, "B Peto CI lo (90%)");
    assert_approx_eq(b_peto_ci.1, 7.173_279_831_489_833, 1e-11, 1e-11, "B Peto CI hi (90%)");

    // Non-estimable O/E HR when O_B == 0 must NOT silently switch to Peto's estimator:
    let early_events = surv_obs(&[1.0, 2.0, 3.0, 4.0], &[true, true, true, true]);
    let all_censored_late = surv_obs(&[5.0, 6.0, 7.0, 8.0], &[false, false, false, false]);
    let hr_zero_b = two_cohort_hazard_ratio(&early_events, &all_censored_late, surv_conf(95.0)).unwrap();
    assert!(hr_zero_b.log_rank_hr.is_nan(), "expected NaN O/E HR when O_B == 0, got {}", hr_zero_b.log_rank_hr);
    assert!(hr_zero_b.log_rank_hr_opt().is_none());
    assert!(hr_zero_b.log_rank_ci.is_none());
    assert!(hr_zero_b.mantel_haenszel_hr.is_nan(), "MH denom S == 0 must be NaN");
    assert!(hr_zero_b.mantel_haenszel_ci.is_none());
    assert!(hr_zero_b.peto_one_step_hr.is_finite(), "Peto remains estimable since V > 0");
    assert!(hr_zero_b.peto_one_step_ci.is_some());

    // Swapped zero-event arm (O_A == 0, O_B > 0, E_A > 0, E_B > 0): OE HR is 0.0, CI is None.
    let hr_zero_a = two_cohort_hazard_ratio(&all_censored_late, &early_events, surv_conf(95.0)).unwrap();
    assert_approx_eq(hr_zero_a.log_rank_hr, 0.0, 1e-15, 0.0, "O_A == 0 gives OE HR = 0");
    assert!(hr_zero_a.log_rank_ci.is_none(), "O_A == 0 cannot form log-scale Wald CI");
    assert_approx_eq(hr_zero_a.mantel_haenszel_hr, 0.0, 1e-15, 0.0, "O_A == 0 gives MH HR = 0");
    assert!(hr_zero_a.mantel_haenszel_ci.is_none());

    // All-censored cohorts: all three HRs & CIs must be non-estimable (NaN, None) cleanly.
    let c_none_a = surv_obs(&[1.0, 3.0], &[false, false]);
    let c_none_b = surv_obs(&[2.0, 4.0], &[false, false]);
    let hr_none = two_cohort_hazard_ratio(&c_none_a, &c_none_b, surv_conf(95.0)).unwrap();
    assert!(hr_none.log_rank_hr.is_nan() && hr_none.log_rank_ci.is_none());
    assert!(hr_none.mantel_haenszel_hr.is_nan() && hr_none.mantel_haenszel_ci.is_none());
    assert!(hr_none.peto_one_step_hr.is_nan() && hr_none.peto_one_step_ci.is_none());

    // End-to-end Survival ResultSheet: 2-cohort emits all 3 finite HR scalars; 3-cohort with an
    // all-censored arm omits non-estimable O/E HR & CI cleanly without failing float sanitization.
    let mut srv2 = SurvivalTable::new(2, 14).unwrap();
    for (r, o) in a.iter().enumerate() {
        srv2.times[r] = Cell::number(o.time);
        srv2.cohorts[0].cells[r][0] = Cell::number(if o.status == SurvivalStatus::Event { 1.0 } else { 0.0 });
    }
    for (r, o) in b.iter().enumerate() {
        srv2.times[7 + r] = Cell::number(o.time);
        srv2.cohorts[1].cells[7 + r][0] = Cell::number(if o.status == SurvivalStatus::Event { 1.0 } else { 0.0 });
    }
    let sheet2 = curvebook_doc::DataSheet::new(SheetId::new("srv-2"), "Surv2", TableArchetype::Survival(srv2)).unwrap();
    let km_spec = |sid: &str| {
        AnalysisSpec::new(
            SheetId::new(format!("r-{sid}")),
            SheetId::new(sid),
            AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
                log_rank_mantel_cox: true,
                gehan_breslow_wilcoxon: false,
                trend_test: false,
                asymmetrical_greenwood_ci: false,
                multiplicity: MultiplicitySpec::default(),
                mv_time_column: None,
                mv_status_column: None,
                mv_group_column: None,
                event_code: None,
                censored_code: None,
                treat_other_as: Default::default(),
                ratio_median_ci: false,
                mv_status_columns: Vec::new(),
                mv_group_columns: Vec::new(),
                compute_rmst: false,
                rmst_horizon: None,
            }),
        )
        .unwrap()
    };
    let rs2 = run_analysis(&sheet2, &km_spec("srv-2")).unwrap();
    let sc = |k: &str| rs2.scalars.iter().find(|s| s.key == k).unwrap().value;
    assert_approx_eq(sc("Hazard ratio (log-rank)"), hr_a.log_rank_hr, 1e-12, 1e-12, "sheet OE HR");
    assert_approx_eq(sc("Hazard ratio (Mantel-Haenszel)"), hr_a.mantel_haenszel_hr, 1e-12, 1e-12, "sheet MH HR");
    assert_approx_eq(sc("Hazard ratio (Peto one-step)"), hr_a.peto_one_step_hr, 1e-12, 1e-12, "sheet Peto HR");

    let mut srv3 = SurvivalTable::new(3, 12).unwrap();
    for (r, o) in early_events.iter().enumerate() {
        srv3.times[r] = Cell::number(o.time);
        srv3.cohorts[0].cells[r][0] = Cell::number(1.0);
    }
    for (r, o) in all_censored_late.iter().enumerate() {
        srv3.times[4 + r] = Cell::number(o.time);
        srv3.cohorts[1].cells[4 + r][0] = Cell::number(0.0);
    }
    for (r, t) in [2.5, 4.5, 6.5, 8.5].into_iter().enumerate() {
        srv3.times[8 + r] = Cell::number(t);
        srv3.cohorts[2].cells[8 + r][0] = Cell::number(1.0);
    }
    let sheet3 = curvebook_doc::DataSheet::new(SheetId::new("srv-3"), "Surv3", TableArchetype::Survival(srv3)).unwrap();
    let rs3 = run_analysis(&sheet3, &km_spec("srv-3")).unwrap();
    let pw = rs3.tabs.iter().find(|t| t.id == "survival-pairwise").unwrap();
    assert!(matches!(pw.rows[0][3], ResultCell::Empty), "Cohort 0 vs 1 (O_B == 0) HR cell must be Empty");
    assert!(matches!(pw.rows[0][4], ResultCell::Empty), "Cohort 0 vs 1 (O_B == 0) CI cell must be Empty");
}
#[test]
fn r35_surv_brookmeyer_crowley_confidence_and_s_zero_oracles() {
    // D1 Provenance: R 4.5.2 survival 3.8.3 (survfit conf.type="plain"/"log-log", quantile.survfit).
    // Dataset 1:
    let c1 = surv_obs(&[2.0, 4.0, 6.0, 6.0, 8.0, 12.0, 15.0], &[true, true, true, false, true, true, false]);
    let km_p90 = kaplan_meier_curve("C1", &c1, false, surv_conf(90.0)).unwrap();
    let km_p95 = kaplan_meier_curve("C1", &c1, false, surv_conf(95.0)).unwrap();
    assert_eq!(km_p90.median_ci, (Some(4.0), Some(12.0)));
    assert_eq!(km_p95.median_ci, (Some(4.0), None));

    // Log-log CIs must also respond to confidence level (80% -> (4, 12) vs 90% -> (2, None)):
    let km_ll80 = kaplan_meier_curve("C1", &c1, true, surv_conf(80.0)).unwrap();
    let km_ll90 = kaplan_meier_curve("C1", &c1, true, surv_conf(90.0)).unwrap();
    assert_eq!(km_ll80.median_ci, (Some(4.0), Some(12.0)));
    assert_eq!(km_ll90.median_ci, (Some(2.0), None));

    // All-uncensored n=4 & n=6 edge cases where final step reaches S = 0.0 (indeterminate Greenwood SE):
    let all4 = surv_obs(&[2.0, 4.0, 6.0, 8.0], &[true, true, true, true]);
    let km_all4 = kaplan_meier_curve("All4", &all4, false, surv_conf(95.0)).unwrap();
    assert_eq!(km_all4.median_ci, (Some(2.0), None));

    let all6 = surv_obs(&[2.0, 4.0, 6.0, 8.0, 10.0, 12.0], &[true, true, true, true, true, true]);
    let km_all6_plain = kaplan_meier_curve("All6", &all6, false, surv_conf(95.0)).unwrap();
    let km_all6_ll = kaplan_meier_curve("All6", &all6, true, surv_conf(95.0)).unwrap();
    assert_eq!(km_all6_plain.median_ci, (Some(4.0), Some(10.0)));
    assert_eq!(km_all6_ll.median_ci, (Some(2.0), None));

    // Single late event at end (S drops straight from 1.0 to 0.0): no finite-variance steps -> (None, None).
    let last_only = surv_obs(&[2.0, 4.0, 6.0, 8.0], &[false, false, false, true]);
    let km_last = kaplan_meier_curve("LastOnly", &last_only, false, surv_conf(95.0)).unwrap();
    assert_eq!(km_last.median_ci, (None, None));
}
#[test]
fn wf39_cox_categorical_reference_levels_aic_covariance_and_breslow_overlays() {
    let rows = [
        (3.0, 1.0, "Placebo", 62.0),
        (5.0, 1.0, "Placebo", 58.0),
        (7.0, 0.0, "Placebo", 55.0),
        (9.0, 1.0, "Placebo", 65.0),
        (6.0, 1.0, "LowDose", 60.0),
        (8.0, 1.0, "LowDose", 57.0),
        (11.0, 0.0, "LowDose", 54.0),
        (14.0, 1.0, "LowDose", 63.0),
        (10.0, 0.0, "HighDose", 61.0),
        (12.0, 1.0, "HighDose", 59.0),
        (15.0, 0.0, "HighDose", 56.0),
        (18.0, 1.0, "HighDose", 64.0),
        (1.0, 1.0, "HighDose", 70.0),
    ];
    let t_cells: Vec<Cell> = rows.iter().map(|r| Cell::number(r.0)).collect();
    let st_cells: Vec<Cell> = rows.iter().map(|r| Cell::number(r.1)).collect();
    let arm_cells: Vec<Cell> = rows.iter().enumerate().map(|(i, r)| if i == 12 { Cell::excluded_text(r.2) } else { Cell::text(r.2) }).collect();
    let age_cells: Vec<Cell> = rows.iter().map(|r| Cell::number(r.3)).collect();
    let sheet = mv_cells_sheet(
        "cox-cat",
        &[("Time", None, &t_cells), ("Status", None, &st_cells), ("Arm", Some(VariableRole::Categorical), &arm_cells), ("Age", None, &age_cells)],
    );

    let cox_kind = |refs: Vec<(usize, String)>| {
        AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards {
            time_column: 0,
            status_column: 1,
            predictor_columns: vec![2, 3],
            reference_levels: refs,
            tie_method: CoxTieMethod::Breslow,
            formula: None,
            covariate_profiles: Vec::new(),
            nested_comparison: None,
            emit_cox_snell_residuals: false,
            ci_method: Default::default(),
            event_code: None,
            censored_code: None,
            treat_other_as: Default::default(),
        })
    };
    let res_low = run_kind(&sheet, cox_kind(vec![(2, String::from("LowDose"))])).unwrap();
    assert_diagnostics_only(&res_low, "Cox categorical");

    let ph_tab = tab_by_id(&res_low, "cox-ph");
    let names = vec![String::from("Arm[Placebo vs LowDose]"), String::from("Arm[HighDose vs LowDose]"), String::from("Age")];
    assert_eq!(ph_tab.row_labels, names);

    let subjects: Vec<CoxSubject> = rows[..12]
        .iter()
        .map(|&(t, st, arm, age)| CoxSubject {
            time: t,
            event: st != 0.0,
            x: vec![if arm == "Placebo" { 1.0 } else { 0.0 }, if arm == "HighDose" { 1.0 } else { 0.0 }, age],
        })
        .collect();
    let oracle = cox_ph_regression(&subjects, &names, CoxTieMethod::Breslow, ConfidenceLevel::default()).unwrap();
    let expected_aic = -2.0 * oracle.log_lik_model + 2.0 * 3.0;
    assert_approx(scalar_value(&res_low, "AIC", None), expected_aic, 1e-10, "Cox AIC scalar");

    let res_def = run_kind(&sheet, cox_kind(Vec::new())).unwrap();
    let ph_def = tab_by_id(&res_def, "cox-ph");
    assert_eq!(ph_def.row_labels, vec!["Arm[LowDose vs Placebo]", "Arm[HighDose vs Placebo]", "Age"]);
    assert_approx(scalar_value(&res_def, "AIC", None), expected_aic, 1e-8, "Cox AIC invariant to ref level");
    assert_approx(cell_num(&ph_def.rows[0][0]), -cell_num(&ph_tab.rows[0][0]), 1e-7, "Reciprocal reference contrast beta");

    let cov_tab = tab_by_id(&res_low, "cox-covariance");
    assert_eq!((cov_tab.kind, &cov_tab.column_headers, &cov_tab.row_labels), (ResultTabKind::CovarianceMatrix, &names, &names));
    for i in 0..3 {
        assert_approx(cell_num(&cov_tab.rows[i][i]), 1.0, 1e-12, "Correlation matrix diagonal == 1");
        for j in 0..3 {
            let v = cell_num(&cov_tab.rows[i][j]);
            assert!((-1.0 - 1e-12..=1.0 + 1e-12).contains(&v), "corr out of [-1, 1]: {v}");
            assert_approx(v, oracle.correlation_matrix[i][j], 1e-12, "Correlation matches oracle");
            assert_approx(v, cell_num(&cov_tab.rows[j][i]), 1e-12, "Correlation symmetric");
        }
    }

    assert_eq!(res_low.fitted_curves.len(), 1 + oracle.covariates.len());
    let base_curve = res_low.fitted_curves.iter().find(|c| c.equation_id == "cox_baseline" && c.data_set_index == 0).unwrap();
    assert_eq!(base_curve.points.len(), oracle.baseline_survival.len() + 1);
    assert_approx(base_curve.points[0].x, 0.0, 1e-12, "baseline curve t=0");
    assert_approx(base_curve.points[0].y, 1.0, 1e-12, "baseline curve S0(0)=1");
    for (idx, bpt) in oracle.baseline_survival.iter().enumerate() {
        assert_approx(base_curve.points[idx + 1].x, bpt.time, 1e-12, "baseline curve time");
        assert_approx(base_curve.points[idx + 1].y, (-bpt.cum_hazard).exp().clamp_or_lo(0.0, 1.0), 1e-12, "baseline curve S0(t)");
    }
    for (j, cov) in oracle.covariates.iter().enumerate() {
        let cov_curve = res_low.fitted_curves.iter().find(|c| c.equation_id == "cox_covariate" && c.data_set_index == j + 1).unwrap();
        assert_eq!(cov_curve.points.len(), base_curve.points.len());
        let exp_b = cov.beta.clamp_or_lo(-50.0, 50.0).exp();
        for (k, pt) in cov_curve.points.iter().enumerate() {
            assert_approx(pt.x, base_curve.points[k].x, 1e-12, "covariate curve x");
            assert_approx(pt.y, base_curve.points[k].y.powf(exp_b).clamp_or_lo(0.0, 1.0), 1e-12, "covariate shifted survival S0^exp(beta)");
        }
    }
}

#[test]
fn kaplan_meier_rmst_degenerate_and_edge_cases() {
    use curvebook_stats::survival::{kaplan_meier_curve, kaplan_meier_rmst};

    let obs_censored = [
        SurvivalObservation { row: 0, time: 2.0, status: SurvivalStatus::Censored },
        SurvivalObservation { row: 1, time: 5.0, status: SurvivalStatus::Censored },
        SurvivalObservation { row: 2, time: 10.0, status: SurvivalStatus::Censored },
    ];
    let obs_tied = [
        SurvivalObservation { row: 0, time: 3.0, status: SurvivalStatus::Event },
        SurvivalObservation { row: 1, time: 3.0, status: SurvivalStatus::Event },
        SurvivalObservation { row: 2, time: 3.0, status: SurvivalStatus::Censored },
        SurvivalObservation { row: 3, time: 6.0, status: SurvivalStatus::Event },
        SurvivalObservation { row: 4, time: 8.0, status: SurvivalStatus::Censored },
    ];
    let obs_group_c = [
        SurvivalObservation { row: 0, time: 1.0, status: SurvivalStatus::Event },
        SurvivalObservation { row: 1, time: 4.0, status: SurvivalStatus::Event },
        SurvivalObservation { row: 2, time: 9.0, status: SurvivalStatus::Censored },
    ];

    let km_cens = kaplan_meier_curve("AllCensored", &obs_censored, true, ConfidenceLevel::DEFAULT_95).unwrap();
    let km_tied = kaplan_meier_curve("Tied", &obs_tied, true, ConfidenceLevel::DEFAULT_95).unwrap();
    let km_c = kaplan_meier_curve("GroupC", &obs_group_c, true, ConfidenceLevel::DEFAULT_95).unwrap();

    // 1. Invalid tau: <= 0, non-finite, or beyond smallest group's max follow-up (8.0)
    for bad_tau in [0.0, -2.5, f64::NAN, f64::INFINITY, 8.01, 10.0] {
        assert!(
            matches!(
                kaplan_meier_rmst(&[km_cens.clone(), km_tied.clone()], Some(bad_tau), ConfidenceLevel::DEFAULT_95),
                Err(StatsError::InvalidParameter { name: "rmst_horizon", .. })
            ),
            "expected InvalidParameter for bad tau={bad_tau}"
        );
    }

    // 2. Zero events / all-censored data: RMST == tau, SE == 0, CI == (tau, tau), single group has no comparisons
    let single_cens = kaplan_meier_rmst(std::slice::from_ref(&km_cens), None, ConfidenceLevel::DEFAULT_95).unwrap();
    assert!(single_cens.tau_is_default);
    assert_approx(single_cens.tau, 10.0, 1e-12, "single all-censored default tau");
    assert_eq!(single_cens.groups.len(), 1);
    assert!(single_cens.comparisons.is_empty(), "single group must produce no comparison rows");
    assert_approx(single_cens.groups[0].rmst, 10.0, 1e-12, "all-censored RMST == tau");
    assert_approx(single_cens.groups[0].se, 0.0, 1e-12, "all-censored SE == 0");
    assert_approx(single_cens.groups[0].ci.0, 10.0, 1e-12, "all-censored CI lo");
    assert_approx(single_cens.groups[0].ci.1, 10.0, 1e-12, "all-censored CI hi");

    // 3. Two identical all-censored groups: diff == 0, p == 1, ratio == 1, p == 1
    let two_cens = kaplan_meier_rmst(&[km_cens.clone(), km_cens.clone()], Some(5.0), ConfidenceLevel::DEFAULT_95).unwrap();
    assert_eq!(two_cens.comparisons.len(), 1);
    assert_approx(two_cens.comparisons[0].diff, 0.0, 1e-12, "zero-event diff");
    assert_approx(two_cens.comparisons[0].diff_p_value, 1.0, 1e-12, "zero-event diff p");
    assert_approx(two_cens.comparisons[0].ratio.unwrap(), 1.0, 1e-12, "zero-event ratio");
    assert_approx(two_cens.comparisons[0].ratio_p_value.unwrap(), 1.0, 1e-12, "zero-event ratio p");

    // 4. Tied times: hand-verified integral for obs_tied at tau = 8.0
    // [0, 3): S=1.0 -> 3.0; at t=3: n=5, d=2, c=1 -> S=3/5=0.6;
    // [3, 6): S=0.6 -> 1.8; at t=6: n=2, d=1 -> S=0.3;
    // [6, 8): S=0.3 -> 0.6; total RMST = 5.4.
    let single_tied = kaplan_meier_rmst(std::slice::from_ref(&km_tied), None, ConfidenceLevel::DEFAULT_95).unwrap();
    assert_approx(single_tied.groups[0].rmst, 5.4, 1e-12, "tied RMST");
    assert!(single_tied.groups[0].se > 0.0 && single_tied.groups[0].se.is_finite());

    // 5. Three groups: default tau = min(10, 8, 9) = 8, 3 pairwise comparisons
    let three = kaplan_meier_rmst(&[km_cens, km_tied, km_c], None, ConfidenceLevel::DEFAULT_95).unwrap();
    assert_approx(three.tau, 8.0, 1e-12, "3-group default tau");
    assert_eq!(three.groups.len(), 3);
    assert_eq!(three.comparisons.len(), 3);
}

#[test]
fn cb020_rmst_scaling_avoids_intermediate_variance_overflow_and_underflow() {
    use curvebook_stats::survival::{kaplan_meier_curve, kaplan_meier_rmst};

    let build_cohorts = |scale: f64| {
        let obs_a = [
            SurvivalObservation { row: 0, time: 1.0 * scale, status: SurvivalStatus::Event },
            SurvivalObservation { row: 1, time: 2.0 * scale, status: SurvivalStatus::Event },
            SurvivalObservation { row: 2, time: 3.0 * scale, status: SurvivalStatus::Censored },
            SurvivalObservation { row: 3, time: 4.0 * scale, status: SurvivalStatus::Censored },
        ];
        let obs_b = [
            SurvivalObservation { row: 0, time: 1.5 * scale, status: SurvivalStatus::Event },
            SurvivalObservation { row: 1, time: 3.0 * scale, status: SurvivalStatus::Event },
            SurvivalObservation { row: 2, time: 3.5 * scale, status: SurvivalStatus::Censored },
            SurvivalObservation { row: 3, time: 4.0 * scale, status: SurvivalStatus::Censored },
        ];
        let km_a = kaplan_meier_curve("A", &obs_a, false, ConfidenceLevel::DEFAULT_95).unwrap();
        let km_b = kaplan_meier_curve("B", &obs_b, false, ConfidenceLevel::DEFAULT_95).unwrap();
        kaplan_meier_rmst(&[km_a, km_b], Some(4.0 * scale), ConfidenceLevel::DEFAULT_95).unwrap()
    };

    let ref_1 = build_cohorts(1.0);
    // Analytical check at scale = 1.0 for Arm A:
    // t=1: n=4, d=1, S=0.75; t=2: n=3, d=1, S=0.50; tau=4:
    // RMST_A = 1*1 + 0.75*1 + 0.50*2 = 2.75.
    // Remaining tail areas: I(1..4) = 1.75, I(2..4) = 1.00.
    // Var = (1/(4*3))*1.75^2 + (1/(3*2))*1.00^2 = 49/192 + 1/6 = 81/192 = 27/64 -> SE = sqrt(27/64).
    assert_approx(ref_1.groups[0].rmst, 2.75, 1e-12, "analytical two-event RMST_A");
    assert_approx(ref_1.groups[0].se, (27.0_f64 / 64.0).sqrt(), 1e-12, "analytical two-event SE_A");

    for scale in [1.0e155_f64, 1.0e-155_f64] {
        let res = build_cohorts(scale);
        assert!(res.groups[0].se.is_finite() && res.groups[0].se > 0.0, "SE_A finite & >0 at scale {scale:e}");
        assert!(res.groups[1].se.is_finite() && res.groups[1].se > 0.0, "SE_B finite & >0 at scale {scale:e}");
        assert!(res.comparisons[0].diff_se.is_finite() && res.comparisons[0].diff_se > 0.0, "diff_se finite & >0 at scale {scale:e}");
        assert!((res.groups[0].rmst / scale - ref_1.groups[0].rmst).abs() < 1e-12, "RMST_A scales at {scale:e}");
        assert!((res.groups[0].se / scale - ref_1.groups[0].se).abs() < 1e-12, "SE_A scales at {scale:e}");
        assert!((res.groups[1].se / scale - ref_1.groups[1].se).abs() < 1e-12, "SE_B scales at {scale:e}");
        assert!((res.comparisons[0].diff_se / scale - ref_1.comparisons[0].diff_se).abs() < 1e-12, "diff_se scales at {scale:e}");
        assert_approx(res.comparisons[0].diff_p_value, ref_1.comparisons[0].diff_p_value, 1e-12, "diff P invariant");
        assert_approx(res.comparisons[0].ratio_p_value.unwrap(), ref_1.comparisons[0].ratio_p_value.unwrap(), 1e-12, "ratio P invariant");
    }
}

#[test]
fn cb085_schoenfeld_exact_score_test_matches_survival_3_km_and_rank() {
    use curvebook_stats::survival::{SchoenfeldTimeTransform, cox_ph_regression_with_schoenfeld_transform};

    let conf = ConfidenceLevel::DEFAULT_95;

    // 1. Two-covariate untied cohort cross-validated against R `survival::cox.zph` (>= 3.0) for `km` (default) and `rank`.
    let t = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0, 12.0, 15.0];
    let e = [true, true, true, false, true, true, true, false, true, true, true, false];
    let x1 = [2.1, -1.3, 0.5, 1.2, -0.7, 1.8, -0.2, 0.9, -1.5, 0.3, -2.0, 1.1];
    let x2 = [0.4, 1.2, -0.8, 0.3, 1.5, -1.1, 0.7, -0.4, 1.9, -0.6, 0.2, -1.3];
    let subjects: Vec<CoxSubject> = (0..t.len()).map(|i| CoxSubject { time: t[i], event: e[i], x: vec![x1[i], x2[i]] }).collect();
    let names = vec![String::from("x1"), String::from("x2")];

    let fit_km_default = cox_ph_regression(&subjects, &names, CoxTieMethod::Efron, conf).unwrap();
    let fit_km_explicit =
        cox_ph_regression_with_schoenfeld_transform(&subjects, &names, CoxTieMethod::Efron, conf, SchoenfeldTimeTransform::Km).unwrap();
    assert_approx_eq(fit_km_default.global_schoenfeld_chi2, fit_km_explicit.global_schoenfeld_chi2, 1e-14, 1e-14, "KM default matches explicit");
    // oracle: R survival::cox.zph (>= 3.0, transform="km")
    assert_approx_eq(fit_km_default.covariates[0].schoenfeld_p, 0.233_293_4, 1e-5, 1e-5, "untied KM x1 p");
    assert_approx_eq(fit_km_default.covariates[1].schoenfeld_p, 0.230_587_5, 1e-5, 1e-5, "untied KM x2 p");
    // oracle: R survival::cox.zph (>= 3.0, transform="km")
    assert_approx_eq(fit_km_default.global_schoenfeld_chi2, 1.554_501, 1e-5, 1e-5, "untied KM global chi2");
    assert_approx_eq(fit_km_default.global_schoenfeld_p, 0.459_668_2, 1e-5, 1e-5, "untied KM global p");

    let fit_rank = cox_ph_regression_with_schoenfeld_transform(&subjects, &names, CoxTieMethod::Efron, conf, SchoenfeldTimeTransform::Rank).unwrap();
    // oracle: R survival::cox.zph (>= 3.0, transform="rank")
    assert_approx_eq(fit_rank.covariates[0].schoenfeld_p, 0.259_994_3, 1e-5, 1e-5, "untied Rank x1 p");
    assert_approx_eq(fit_rank.covariates[1].schoenfeld_p, 0.232_861_2, 1e-5, 1e-5, "untied Rank x2 p");
    // oracle: R survival::cox.zph (>= 3.0, transform="rank")
    assert_approx_eq(fit_rank.global_schoenfeld_chi2, 1.488_584, 1e-5, 1e-5, "untied Rank global chi2");
    assert_approx_eq(fit_rank.global_schoenfeld_p, 0.475_070_6, 1e-5, 1e-5, "untied Rank global p");

    // 2. Tied failure times across Breslow, Efron, and Exact tie handlers (`km` and `rank`).
    let t_tie = [2.0, 2.0, 4.0, 6.0, 6.0, 6.0, 8.0, 10.0, 12.0, 14.0];
    let e_tie = [true, true, true, true, true, false, true, true, false, true];
    let x_tie = [0.5, 1.2, -0.4, 0.8, -0.9, 1.1, 0.3, -1.2, 0.7, -0.1];
    let sub_tie: Vec<CoxSubject> = (0..t_tie.len()).map(|i| CoxSubject { time: t_tie[i], event: e_tie[i], x: vec![x_tie[i]] }).collect();
    let single_name = vec![String::from("x")];

    for (tie, exp_km_chi2, exp_km_p, exp_rk_chi2, exp_rk_p) in [
        (CoxTieMethod::Breslow, 1.811_861, 0.178_285_1, 1.524_353, 0.216_962_0),
        (CoxTieMethod::Efron, 1.940_897, 0.163_571_1, 1.644_775, 0.199_671_5),
    ] {
        let km = cox_ph_regression(&sub_tie, &single_name, tie, conf).unwrap();
        assert_approx_eq(km.global_schoenfeld_chi2, exp_km_chi2, 1e-5, 1e-5, &format!("{tie:?} KM global chi2"));
        assert_approx_eq(km.global_schoenfeld_p, exp_km_p, 1e-5, 1e-5, &format!("{tie:?} KM global p"));
        assert_approx_eq(km.covariates[0].schoenfeld_p, exp_km_p, 1e-5, 1e-5, &format!("{tie:?} KM x p"));

        let rk = cox_ph_regression_with_schoenfeld_transform(&sub_tie, &single_name, tie, conf, SchoenfeldTimeTransform::Rank).unwrap();
        assert_approx_eq(rk.global_schoenfeld_chi2, exp_rk_chi2, 1e-5, 1e-5, &format!("{tie:?} Rank global chi2"));
        assert_approx_eq(rk.global_schoenfeld_p, exp_rk_p, 1e-5, 1e-5, &format!("{tie:?} Rank global p"));
    }

    // Exact conditional tie handler uses conditional moments `mu_d / d` and `cov_d`
    // (R `residuals.coxph(..., "schoenfeld")` raises an error on `ties="exact"`), producing finite, valid PH statistics.
    let exact_km = cox_ph_regression(&sub_tie, &single_name, CoxTieMethod::Exact, conf).unwrap();
    let exact_rk =
        cox_ph_regression_with_schoenfeld_transform(&sub_tie, &single_name, CoxTieMethod::Exact, conf, SchoenfeldTimeTransform::Rank).unwrap();
    assert!(exact_km.global_schoenfeld_chi2.is_finite() && exact_km.global_schoenfeld_chi2 > 0.0);
    assert!((0.0..=1.0).contains(&exact_km.global_schoenfeld_p));
    assert!(exact_rk.global_schoenfeld_chi2.is_finite() && exact_rk.global_schoenfeld_chi2 > 0.0);
    assert!((0.0..=1.0).contains(&exact_rk.global_schoenfeld_p));
    // Verify Exact matches Breslow/Efron on untied cohorts.
    let exact_untied =
        cox_ph_regression_with_schoenfeld_transform(&subjects, &names, CoxTieMethod::Exact, conf, SchoenfeldTimeTransform::Km).unwrap();
    assert_approx_eq(exact_untied.global_schoenfeld_chi2, fit_km_default.global_schoenfeld_chi2, 1e-12, 1e-12, "Exact matches Efron on untied data");

    // 3. Single distinct event time still returns NaN cleanly.
    let one_t = [
        CoxSubject { time: 3.0, event: true, x: vec![1.0] },
        CoxSubject { time: 3.0, event: true, x: vec![-1.0] },
        CoxSubject { time: 3.0, event: true, x: vec![0.5] },
        CoxSubject { time: 5.0, event: false, x: vec![0.2] },
    ];
    let deg = cox_ph_regression(&one_t, &single_name, CoxTieMethod::Efron, conf).unwrap();
    assert!(deg.global_schoenfeld_p.is_nan() && deg.covariates[0].schoenfeld_p.is_nan());
}
