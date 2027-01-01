use curvebook_doc::{
    AnalysisKind, Cell, ChecklistStatus, DataSheet, MultiplicitySpec, ResultCell, SheetId, SurvivalAnalysisSpec, SurvivalTable, TableArchetype,
};

use crate::common::{cell_num, run_kind, tab_by_id};

fn survival_sheet(id: &str, arms: &[(&str, &[(f64, bool)])]) -> DataSheet {
    let total_rows: usize = arms.iter().map(|(_, obs)| obs.len()).sum();
    let mut t = SurvivalTable::new(arms.len(), total_rows.max(1)).expect("survival table");
    let mut row = 0_usize;
    for (c, (title, obs)) in arms.iter().enumerate() {
        t.cohorts[c].title = (*title).to_owned();
        for &(time, event) in *obs {
            t.times[row] = Cell::number(time);
            t.cohorts[c].cells[row][0] = Cell::number(if event { 1.0 } else { 0.0 });
            row += 1;
        }
    }
    DataSheet::new(SheetId::new(id), id, TableArchetype::Survival(t)).expect("survival sheet")
}

fn km_default_kind() -> AnalysisKind {
    AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
        log_rank_mantel_cox: true,
        gehan_breslow_wilcoxon: false,
        trend_test: false,
        asymmetrical_greenwood_ci: true,
        multiplicity: MultiplicitySpec::default(),
        mv_time_column: None,
        mv_status_column: None,
        mv_group_column: None,
        event_code: None,
        censored_code: None,
        treat_other_as: Default::default(),
        status_codes: None,
        ratio_median_ci: false,
        mv_status_columns: Vec::new(),
        mv_group_columns: Vec::new(),
        compute_rmst: false,
        rmst_horizon: None,
        reference_group: None,
        display_metric: None,
    })
}

#[test]
fn km_summary_surfaces_events_over_n_and_two_cohort_hr_leads_with_mantel_haenszel() {
    // Moderate separation where Mantel-Haenszel and Pike O/E log-rank agree within 1.5x.
    let sheet = survival_sheet(
        "km-agreeing-hr",
        &[
            ("Vehicle", &[(2.0, true), (4.0, true), (6.0, false), (8.0, true), (10.0, true), (12.0, false)]),
            ("Drug", &[(3.0, true), (5.0, false), (7.0, true), (9.0, true), (11.0, false), (14.0, true)]),
        ],
    );
    let res = run_kind(&sheet, km_default_kind()).expect("km result");

    // 1. km-summary surfaces per-cohort `Events / N` as the leading column.
    let sum = tab_by_id(&res, "km-summary");
    assert_eq!(sum.column_headers[0], "Events / N");
    assert_eq!(sum.rows[0][0], ResultCell::Text(String::from("4 / 6")));
    assert_eq!(sum.rows[1][0], ResultCell::Text(String::from("4 / 6")));
    assert_eq!(cell_num(&sum.rows[0][1]), 6.0);
    assert_eq!(cell_num(&sum.rows[0][2]), 4.0);

    // 2. Hazard ratio tab leads with Mantel-Haenszel and labels O/E and Peto as approximations.
    let hr_tab = tab_by_id(&res, "hazard-ratio");
    assert_eq!(
        hr_tab.column_headers,
        vec!["Hazard ratio", "95% CI", "Median survival (A)", "95% CI (Median A)", "Median survival (B)", "95% CI (Median B)"]
    );
    assert_eq!(hr_tab.row_labels, vec!["Mantel-Haenszel", "Log-rank (O/E approx.)", "Peto one-step (approx.)"]);
    let mh = res.lookup_scalar("Hazard ratio (Mantel-Haenszel)", None).expect("MH scalar");
    let lr = res.lookup_scalar("Hazard ratio (log-rank)", None).expect("LR scalar");
    let peto = res.lookup_scalar("Hazard ratio (Peto one-step)", None).expect("Peto scalar");
    assert!((cell_num(&hr_tab.rows[0][0]) - mh).abs() < 1e-12);
    assert!((cell_num(&hr_tab.rows[1][0]) - lr).abs() < 1e-12);
    assert!((cell_num(&hr_tab.rows[2][0]) - peto).abs() < 1e-12);

    // 3. Agreeing HRs (ratio <= 1.5) emit NO estimator-divergence checklist note.
    let ratio = if mh >= lr { mh / lr } else { lr / mh };
    assert!(ratio <= 1.5, "expected agreeing HRs <= 1.5, got {ratio}");
    assert!(
        res.checklist.iter().all(|c| !c.assumption.contains("Hazard ratio estimator divergence")),
        "agreeing HRs must not emit divergence note: {:?}",
        res.checklist
    );
}

#[test]
fn two_cohort_hr_divergence_note_emits_only_when_mh_and_oe_exceed_one_point_five_fold() {
    // Strongly separated hazards: Arm A fails almost immediately while Arm B survives much longer,
    // causing Pike O/E HR to attenuate relative to Mantel-Haenszel HR (ratio > 1.5).
    let mut arm_a = Vec::new();
    let mut arm_b = Vec::new();
    for i in 1..=20 {
        arm_a.push((i as f64, true));
    }
    for i in 1..=20 {
        arm_b.push((18.0 + (i as f64) * 2.0, true));
    }
    let sheet = survival_sheet("km-diverging-hr", &[("HighRisk", &arm_a), ("LowRisk", &arm_b)]);
    let res = run_kind(&sheet, km_default_kind()).expect("km diverging result");

    let mh = res.lookup_scalar("Hazard ratio (Mantel-Haenszel)", None).expect("MH scalar");
    let lr = res.lookup_scalar("Hazard ratio (log-rank)", None).expect("LR scalar");
    assert!(mh.is_finite() && mh > 0.0 && lr.is_finite() && lr > 0.0);
    let ratio = if mh >= lr { mh / lr } else { lr / mh };
    assert!(ratio > 1.5, "fixture must trigger > 1.5x HR divergence; got mh={mh}, lr={lr}, ratio={ratio}");

    let item =
        res.checklist.iter().find(|c| c.assumption == "Hazard ratio estimator divergence").expect("diverging HRs must emit Info checklist note");
    assert_eq!(item.status, ChecklistStatus::Info);
    assert!(item.explanation.contains("Pike 1972"));
    assert!(item.explanation.contains("Mantel & Haenszel 1959"));
    assert!(item.explanation.contains("Royston & Parmar 2013"));
    assert!(
        !item.explanation.contains("Cox") && !item.explanation.contains("Pair with"),
        "divergence note must stay factual and non-prescriptive (SP3.3/SP10.2): {}",
        item.explanation
    );
    let hr_tab = tab_by_id(&res, "hazard-ratio");
    assert!(hr_tab.footnotes.iter().any(|f| f.contains("Pike 1972") && f.contains("Royston & Parmar 2013")));

    // Zero-event arm (non-estimable MH/LR): must NOT emit divergence note or fail, unavailable
    // Mantel-Haenszel HR/CI cells render em-dash rather than blank Empty cells, and hr_tab
    // explains why Mantel-Haenszel was omitted (SP10.3).
    let zero_ev = survival_sheet(
        "km-zero-ev",
        &[("Events", &[(1.0, true), (2.0, true), (3.0, true)]), ("Censored", &[(4.0, false), (5.0, false), (6.0, false)])],
    );
    let res_zero = run_kind(&zero_ev, km_default_kind()).expect("zero-event arm runs cleanly");
    assert!(res_zero.checklist.iter().all(|c| !c.assumption.contains("Hazard ratio estimator divergence")));
    let zero_hr = tab_by_id(&res_zero, "hazard-ratio");
    assert_eq!(zero_hr.rows[0][0], ResultCell::Text(String::from("\u{2014}")));
    assert_eq!(zero_hr.rows[0][1], ResultCell::Text(String::from("\u{2014}")));
    assert!(
        zero_hr.footnotes.iter().any(|f| f.contains("Mantel-Haenszel hazard ratio and confidence interval are omitted")),
        "omitted MH HR must carry an explanatory footnote (SP10.3): {:?}",
        zero_hr.footnotes
    );
}

#[test]
fn km_rmst_all_censored_and_all_tied_suppress_zero_width_cis_and_false_p() {
    use curvebook_doc::{CiBound, SurvivalAnalysisSpec};
    use curvebook_math::ConfidenceLevel;
    use curvebook_stats_survival::survival::{RmstGroupResult, compare_rmst_groups};

    // 1. All-censored KM + RMST sheet marks zero-SE pointwise and RMST CIs as CiBound::Unavailable.
    let sheet =
        survival_sheet("km-all-cens-rmst", &[("A", &[(1.0, false), (2.0, false), (3.0, false)]), ("B", &[(4.0, false), (5.0, false), (6.0, false)])]);
    let mut spec = km_default_kind();
    if let AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { ref mut compute_rmst, .. }) = spec {
        *compute_rmst = true;
    }
    let rs = run_kind(&sheet, spec).expect("all-censored KM+RMST");
    for tab_id in ["number-at-risk", "km-rmst"] {
        let tab = tab_by_id(&rs, tab_id);
        for row in &tab.rows {
            for cell in row {
                if let ResultCell::ConfidenceInterval { lower: CiBound::Finite(lo), upper: CiBound::Finite(hi) } = *cell {
                    panic!("unexpected zero-width finite CI [{lo}, {hi}] in {tab_id}");
                }
            }
        }
    }

    // 2. Zero-SE distinct RMST contrast: must NOT emit diff_p = 0.0 or zero-width CIs.
    let ga =
        RmstGroupResult { label: String::from("A"), tau: 10.0, rmst: 5.0, se: 0.0, ci: (5.0, 5.0), confidence_level: ConfidenceLevel::DEFAULT_95 };
    let gb =
        RmstGroupResult { label: String::from("B"), tau: 10.0, rmst: 10.0, se: 0.0, ci: (10.0, 10.0), confidence_level: ConfidenceLevel::DEFAULT_95 };
    let cmp = compare_rmst_groups(&ga, &gb, ConfidenceLevel::DEFAULT_95).unwrap();
    assert_eq!(cmp.diff_se, 0.0);
    assert!(cmp.diff_p_value.is_nan(), "zero-SE non-zero RMST diff must not emit P=0, got {}", cmp.diff_p_value);
    assert!(cmp.diff_ci.0.is_nan() && cmp.diff_ci.1.is_nan(), "zero-SE diff_ci must be NaN, got {:?}", cmp.diff_ci);
    assert!(cmp.ratio_ci.is_none(), "zero-SE ratio_ci must be None");
    assert!(cmp.ratio_p_value.is_none(), "zero-SE non-unit ratio_p_value must be None");

    // 3. All-censored KM curve overlays emit ci_lower = None, ci_upper = None (no zero-width [1, 1] bands).
    for fc in &rs.fitted_curves {
        for pt in &fc.points {
            assert!(pt.ci_lower.is_none() && pt.ci_upper.is_none(), "all-censored overlay point must omit CI band: {pt:?}");
        }
    }

    // 4. F42: Pooled survival times differing only by 1 ULP (0.3 vs 0.1+0.2) collapse to a single tie time.
    use curvebook_doc::{SurvivalObservation, SurvivalStatus};
    use curvebook_stats_survival::survival::{compare_survival_curves, kaplan_meier_curve, log_rank_trend_test};
    let mk_t =
        |t: f64| -> Vec<SurvivalObservation> { (0..10).map(|row| SurvivalObservation { row, time: t, status: SurvivalStatus::Event }).collect() };
    let obs_a = mk_t(0.3);
    let obs_b = mk_t(0.1_f64 + 0.2_f64);
    let lr = compare_survival_curves(&[&obs_a, &obs_b], false).unwrap();
    let gbw = compare_survival_curves(&[&obs_a, &obs_b], true).unwrap();
    let trend = log_rank_trend_test(&[&obs_a, &obs_b]).unwrap();
    assert!(lr.p_value.is_nan(), "1-ULP tied survival times must not produce spurious log-rank P={}", lr.p_value);
    assert!(gbw.p_value.is_nan(), "1-ULP tied survival times must not produce spurious Gehan P={}", gbw.p_value);
    assert!(trend.p_value.is_nan(), "1-ULP tied survival times must not produce spurious trend P={}", trend.p_value);
    let mut mixed_single = mk_t(0.3);
    mixed_single.extend(mk_t(0.1_f64 + 0.2_f64));
    let km_single = kaplan_meier_curve("ULP", &mixed_single, true, ConfidenceLevel::DEFAULT_95).unwrap();
    assert_eq!(km_single.steps.len(), 1, "1-ULP tied single cohort must collapse to 1 KM step");

    // 5. Genuine subnormal RMST CI (< 1e-300) is preserved (no 1e-300 floor wiping valid bounds).
    let sub_sheet = survival_sheet("km-subnormal-rmst", &[("A", &[(1e-315, true), (2e-315, true), (3e-315, true), (4e-315, false)])]);
    let mut sub_spec = km_default_kind();
    if let AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { ref mut compute_rmst, .. }) = sub_spec {
        *compute_rmst = true;
    }
    let rs_sub = run_kind(&sub_sheet, sub_spec).expect("subnormal RMST sheet");
    let rmst_tab = tab_by_id(&rs_sub, "km-rmst");
    assert!(
        matches!(rmst_tab.rows[1][2], ResultCell::ConfidenceInterval { lower: CiBound::Finite(lo), upper: CiBound::Finite(hi) } if hi > lo),
        "subnormal RMST CI must remain Finite with hi > lo, got {:?}",
        rmst_tab.rows[1][2]
    );
}

#[test]
fn f58_km_validates_control_column_and_selected_pairs_when_active_cohorts_drop_below_three() {
    use curvebook_doc::MultiplicityMethod;
    use curvebook_stats_core::error::StatsError;

    let mut sheet = survival_sheet(
        "f58-km-3arm",
        &[
            ("Control", &[(2.0, true), (4.0, true), (6.0, false), (8.0, true)]),
            ("Low", &[(3.0, true), (5.0, false), (7.0, true), (9.0, true)]),
            ("High", &[(5.0, true), (8.0, true), (11.0, false), (14.0, true)]),
        ],
    );
    // Exclude every cell of cohort 2 (`High`), reducing active cohorts from 3 -> 2.
    if let TableArchetype::Survival(ref mut t) = sheet.archetype {
        for row in &mut t.cohorts[2].cells {
            for cell in row {
                cell.excluded = true;
            }
        }
    }

    let km_with = |multiplicity: MultiplicitySpec| {
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
            log_rank_mantel_cox: true,
            gehan_breslow_wilcoxon: false,
            trend_test: false,
            asymmetrical_greenwood_ci: true,
            multiplicity,
            mv_time_column: None,
            mv_status_column: None,
            mv_group_column: None,
            event_code: None,
            censored_code: None,
            treat_other_as: Default::default(),
            status_codes: None,
            ratio_median_ci: false,
            mv_status_columns: Vec::new(),
            mv_group_columns: Vec::new(),
            compute_rmst: false,
            rmst_horizon: None,
            reference_group: None,
            display_metric: None,
        })
    };

    let err_ctrl = run_kind(
        &sheet,
        km_with(MultiplicitySpec { method: MultiplicityMethod::Dunnett { control_column: 2 }, control_column: Some(2), ..Default::default() }),
    )
    .expect_err("excluded control cohort must fail even when only 2 cohorts remain");
    assert!(matches!(err_ctrl, StatsError::InvalidParameter { name: "control_column", value } if (value - 2.0).abs() < 1e-12), "{err_ctrl:?}");

    let err_pairs = run_kind(
        &sheet,
        km_with(MultiplicitySpec { method: MultiplicityMethod::Bonferroni, selected_pairs: Some(vec![(0, 2)]), ..Default::default() }),
    )
    .expect_err("excluded selected_pairs cohort must fail even when only 2 cohorts remain");
    assert!(matches!(err_pairs, StatsError::InvalidParameter { name: "selected_pairs", value } if (value - 2.0).abs() < 1e-12), "{err_pairs:?}");

    // Poisoned sentinel (after table.deleteColumns) must also fail when 2 cohorts remain.
    let poison = curvebook_doc::MAX_DATA_SETS + 1;
    let two_arm =
        survival_sheet("f58-km-2arm", &[("Control", &[(2.0, true), (4.0, true), (6.0, true)]), ("Low", &[(3.0, true), (5.0, true), (7.0, true)])]);
    let err_p_ctrl = run_kind(
        &two_arm,
        km_with(MultiplicitySpec {
            method: MultiplicityMethod::Dunnett { control_column: poison },
            control_column: Some(poison),
            ..Default::default()
        }),
    )
    .expect_err("poisoned control_column must fail on 2-cohort KM");
    assert!(
        matches!(err_p_ctrl, StatsError::InvalidParameter { name: "control_column", value } if (value - poison as f64).abs() < 1e-12),
        "{err_p_ctrl:?}"
    );
    let err_p_pair = run_kind(
        &two_arm,
        km_with(MultiplicitySpec { method: MultiplicityMethod::Bonferroni, selected_pairs: Some(vec![(0, poison)]), ..Default::default() }),
    )
    .expect_err("poisoned selected_pairs must fail on 2-cohort KM");
    assert!(
        matches!(err_p_pair, StatsError::InvalidParameter { name: "selected_pairs", value } if (value - poison as f64).abs() < 1e-12),
        "{err_p_pair:?}"
    );

    // Exclude cohort 1 too (leaving 1 active cohort): explicit control_column still fails.
    if let TableArchetype::Survival(ref mut t) = sheet.archetype {
        for row in &mut t.cohorts[1].cells {
            for cell in row {
                cell.excluded = true;
            }
        }
    }
    let err_one = run_kind(
        &sheet,
        km_with(MultiplicitySpec { method: MultiplicityMethod::Dunnett { control_column: 2 }, control_column: Some(2), ..Default::default() }),
    )
    .expect_err("excluded control cohort must fail even when only 1 cohort remains");
    assert!(matches!(err_one, StatsError::InvalidParameter { name: "control_column", value } if (value - 2.0).abs() < 1e-12), "{err_one:?}");
}

#[test]
fn km_boundary_steps_omit_pointwise_cis_and_match_r_survfit_on_interior() {
    use curvebook_doc::{CiBound, SurvivalObservation, SurvivalStatus};
    use curvebook_math::ConfidenceLevel;
    use curvebook_stats_survival::survival::kaplan_meier_curve;
    use curvebook_testkit::oracle::CaseFile;

    let oracles = CaseFile::from_json_str(
        "crates/stats-survival/tests/oracles/km_boundary_and_interior.json",
        include_str!("../oracles/km_boundary_and_interior.json"),
    )
    .expect("valid R survfit KM boundary/interior oracle");
    let cid = "km_leading_censor_ties_and_final_zero_ci95";
    let case = oracles.case(cid).expect("oracle case");
    let times = case.input_f64_vec(&oracles.file, "times").expect("times");
    let events: Vec<bool> =
        case.input_value(&oracles.file, "events").expect("events").as_array().expect("array").iter().map(|v| v.as_bool().expect("bool")).collect();
    let obs: Vec<SurvivalObservation> = times
        .iter()
        .zip(events.iter())
        .enumerate()
        .map(|(row, (&time, &ev))| SurvivalObservation { row, time, status: if ev { SurvivalStatus::Event } else { SurvivalStatus::Censored } })
        .collect();
    let pairs: Vec<(f64, bool)> = times.iter().copied().zip(events.iter().copied()).collect();

    for log_log in [true, false] {
        let km = kaplan_meier_curve("Cohort", &obs, log_log, ConfidenceLevel::DEFAULT_95).expect("km curve");
        assert_eq!(km.steps.len(), 10, "leading censor + 8 interior (incl. censoring-only and tied) + final zero");

        // Boundary S(t) = 1.0 (leading censor) and S(t) = 0.0 (final event) MUST serialize null, never [1, 1] or [0, 0].
        let first = &km.steps[0];
        let last = km.steps.last().expect("final step");
        assert_eq!(first.survival, 1.0);
        assert_eq!(last.survival, 0.0);
        for (name, step) in [("leading S=1", first), ("final S=0", last)] {
            assert_eq!(
                (step.ci_lower, step.ci_upper),
                (None, None),
                "log_log={log_log} {name} must omit pointwise CI as None, got ({:?}, {:?})",
                step.ci_lower,
                step.ci_upper
            );
        }

        // Interior steps (0 < S(t) < 1) match independent R 4.6.1 survival::survfit oracle exactly.
        let int_steps = &km.steps[1..9];
        let int_times: Vec<f64> = int_steps.iter().map(|s| s.time).collect();
        let int_surv: Vec<f64> = int_steps.iter().map(|s| s.survival).collect();
        let int_se: Vec<f64> = int_steps.iter().map(|s| s.greenwood_se).collect();
        let int_lo: Vec<f64> = int_steps.iter().map(|s| s.ci_lower.expect("interior finite lower")).collect();
        let int_hi: Vec<f64> = int_steps.iter().map(|s| s.ci_upper.expect("interior finite upper")).collect();
        oracles.assert_assertion(cid, "interior_times", int_times);
        oracles.assert_assertion(cid, "interior_survival", int_surv);
        oracles.assert_assertion(cid, "interior_greenwood_se", int_se);
        if log_log {
            oracles.assert_assertion(cid, "interior_loglog_lower", int_lo);
            oracles.assert_assertion(cid, "interior_loglog_upper", int_hi);
        } else {
            oracles.assert_assertion(cid, "interior_plain_lower", int_lo);
            oracles.assert_assertion(cid, "interior_plain_upper", int_hi);
        }

        // Censoring-only interior step at t=10 leaves S, SE, and CIs identical to t=8 while dropping next risk set.
        assert_eq!(km.steps[5].n_events, 0);
        assert_eq!(km.steps[5].n_censored, 1);
        assert_eq!(km.steps[5].survival, km.steps[4].survival);
        assert_eq!(km.steps[5].greenwood_se, km.steps[4].greenwood_se);
        assert_eq!(km.steps[6].n_at_risk, km.steps[5].n_at_risk - 1);
    }

    // All-censored cohort: S(t) = 1.0 everywhere, pointwise CIs omitted, median undefined.
    let all_cens_obs: Vec<SurvivalObservation> = [2.0, 5.0, 9.0, 14.0]
        .into_iter()
        .enumerate()
        .map(|(row, time)| SurvivalObservation { row, time, status: SurvivalStatus::Censored })
        .collect();
    let km_cens = kaplan_meier_curve("AllCens", &all_cens_obs, true, ConfidenceLevel::DEFAULT_95).expect("all-censored km");
    assert_eq!(km_cens.median_survival, None);
    assert_eq!(km_cens.median_ci, (None, None));
    for s in &km_cens.steps {
        assert_eq!(s.survival, 1.0);
        assert_eq!((s.ci_lower, s.ci_upper), (None, None), "all-censored step must omit CI");
    }

    // Rendered ResultSheet (number-at-risk table + fitted_curves overlay) marks boundary CIs unavailable with SP10.3 footnote.
    let sheet = survival_sheet("km-boundary-sheet", &[("Cohort", &pairs)]);
    let rs = run_kind(&sheet, km_default_kind()).expect("km result sheet");
    let nar = tab_by_id(&rs, "number-at-risk");
    assert_eq!(nar.rows[0][5], ResultCell::ConfidenceInterval { lower: CiBound::Unavailable, upper: CiBound::Unavailable });
    assert_eq!(nar.rows[9][5], ResultCell::ConfidenceInterval { lower: CiBound::Unavailable, upper: CiBound::Unavailable });
    for row in &nar.rows[1..9] {
        assert!(
            matches!(row[5], ResultCell::ConfidenceInterval { lower: CiBound::Finite(_), upper: CiBound::Finite(_) }),
            "interior row must preserve finite CI, got {:?}",
            row[5]
        );
    }
    assert!(
        nar.footnotes.iter().any(|f| f.contains("S(t) = 1") && f.contains("S(t) = 0") && f.contains("indeterminate")),
        "SP10.3 footnote must explain both zero-variance S(t)=1 and indeterminate S(t)=0 boundaries: {:?}",
        nar.footnotes
    );
    assert_eq!(nar.rows[9][7], ResultCell::Text(String::from("Unavailable")), "Greenwood SE must be Unavailable when S(t) = 0");
    assert!(
        matches!(nar.rows[0][7], ResultCell::Number { value, .. } if value == 0.0),
        "Greenwood SE must remain 0 before the first event, got {:?}",
        nar.rows[0][7]
    );
    let curve = &rs.fitted_curves[0];
    assert!(curve.points[0].ci_lower.is_none() && curve.points[0].ci_upper.is_none());
    assert!(curve.points[1].ci_lower.is_none() && curve.points[1].ci_upper.is_none());
    assert!(curve.points.last().expect("final overlay").ci_lower.is_none());
    assert!(curve.points.last().expect("final overlay").ci_upper.is_none());
    for pt in &curve.points[2..10] {
        assert!(pt.ci_lower.is_some() && pt.ci_upper.is_some(), "interior overlay must keep finite CI: {pt:?}");
    }
}

#[test]
fn km_reference_group_reverses_hr_reports_undefined_reciprocal_and_refuses_missing_target() {
    use curvebook_doc::{CiBound, StableGroupRef};
    use curvebook_stats_core::error::StatsError;

    let km_with_ref = |reference_group: Option<StableGroupRef>| {
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
            log_rank_mantel_cox: true,
            gehan_breslow_wilcoxon: false,
            trend_test: false,
            asymmetrical_greenwood_ci: true,
            multiplicity: MultiplicitySpec::default(),
            mv_time_column: None,
            mv_status_column: None,
            mv_group_column: None,
            event_code: None,
            censored_code: None,
            status_codes: None,
            treat_other_as: Default::default(),
            ratio_median_ci: true,
            mv_status_columns: Vec::new(),
            mv_group_columns: Vec::new(),
            compute_rmst: false,
            rmst_horizon: None,
            reference_group,
            display_metric: None,
        })
    };
    let ci_bounds = |cell: &ResultCell| -> (f64, f64) {
        match cell {
            ResultCell::ConfidenceInterval { lower: CiBound::Finite(lo), upper: CiBound::Finite(hi) } => (*lo, *hi),
            other => panic!("expected finite CI, got {other:?}"),
        }
    };

    let sh = survival_sheet(
        "km-ref-dir",
        &[
            ("ArmA", &[(2.0, true), (4.0, true), (6.0, false), (8.0, true), (10.0, false)]),
            ("ArmB", &[(3.0, false), (5.0, true), (9.0, true), (12.0, false), (15.0, true)]),
        ],
    );
    let r_def = run_kind(&sh, km_with_ref(None)).unwrap();
    let r_ref_b = run_kind(&sh, km_with_ref(Some(StableGroupRef::Column { index: 1 }))).unwrap();
    let r_ref_a = run_kind(&sh, km_with_ref(Some(StableGroupRef::Column { index: 0 }))).unwrap();

    let hr_def = cell_num(&tab_by_id(&r_def, "hazard-ratio").rows[0][0]);
    let hr_b = cell_num(&tab_by_id(&r_ref_b, "hazard-ratio").rows[0][0]);
    let hr_a = cell_num(&tab_by_id(&r_ref_a, "hazard-ratio").rows[0][0]);
    assert!((hr_def - hr_b).abs() < 1e-12, "historic order matches ArmB reference");
    assert!((hr_a - 1.0 / hr_b).abs() < 1e-12, "reversing reference must invert HR: hr_b={hr_b}, hr_a={hr_a}");
    let (lo_b, hi_b) = ci_bounds(&tab_by_id(&r_ref_b, "hazard-ratio").rows[0][1]);
    let (lo_a, hi_a) = ci_bounds(&tab_by_id(&r_ref_a, "hazard-ratio").rows[0][1]);
    assert!((lo_a - 1.0 / hi_b).abs() < 1e-12 && (hi_a - 1.0 / lo_b).abs() < 1e-12);
    assert!(tab_by_id(&r_ref_a, "hazard-ratio").footnotes.iter().any(|f| f.contains("Group A = \"ArmB\", Group B = \"ArmA\"")));

    // Undefined reciprocal: zero events in ArmA -> choosing ArmA as reference reports MH HR/CI unavailable cleanly.
    let zero_ev = survival_sheet(
        "km-zero-ev",
        &[("ZeroEv", &[(2.0, false), (4.0, false), (6.0, false), (8.0, false)]), ("Events", &[(3.0, true), (5.0, true), (7.0, true), (9.0, false)])],
    );
    let r_zero_ref = run_kind(&zero_ev, km_with_ref(Some(StableGroupRef::Level { label: String::from("ZeroEv") }))).unwrap();
    let hr_tab_z = tab_by_id(&r_zero_ref, "hazard-ratio");
    assert!(
        matches!(hr_tab_z.rows[0][0], ResultCell::Text(ref s) if s == "\u{2014}"),
        "expected em-dash for undefined MH HR, got {:?}",
        hr_tab_z.rows[0][0]
    );
    assert!(hr_tab_z.footnotes.iter().any(|f| f.contains("Mantel-Haenszel hazard ratio and confidence interval are omitted")));

    // Missing reference target fails with typed error (never clamps to 0).
    let err_col = run_kind(&sh, km_with_ref(Some(StableGroupRef::Column { index: 7 }))).unwrap_err();
    assert!(matches!(err_col, StatsError::MissingColumn { index: 7 }), "{err_col:?}");
    let err_lvl = run_kind(&sh, km_with_ref(Some(StableGroupRef::Level { label: String::from("Ghost") }))).unwrap_err();
    assert!(matches!(err_lvl, StatsError::ReferenceLevelWithoutData { ref level } if level == "Ghost"), "{err_lvl:?}");

    // 3+ cohorts with AllPairs (Bonferroni): reference cohort is placed second in every pair containing it.
    let sh3 = survival_sheet(
        "km-ref-3",
        &[
            ("ArmA", &[(2.0, true), (4.0, true), (6.0, false), (8.0, true), (10.0, false)]),
            ("ArmB", &[(3.0, false), (5.0, true), (9.0, true), (12.0, false), (15.0, true)]),
            ("ArmC", &[(1.0, false), (7.0, false), (11.0, true), (14.0, false), (18.0, true)]),
        ],
    );
    let km3_with_ref = |reference_group: Option<StableGroupRef>, mult: MultiplicitySpec| {
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
            log_rank_mantel_cox: true,
            gehan_breslow_wilcoxon: false,
            trend_test: false,
            asymmetrical_greenwood_ci: true,
            multiplicity: mult,
            mv_time_column: None,
            mv_status_column: None,
            mv_group_column: None,
            event_code: None,
            censored_code: None,
            status_codes: None,
            treat_other_as: Default::default(),
            ratio_median_ci: false,
            mv_status_columns: Vec::new(),
            mv_group_columns: Vec::new(),
            compute_rmst: false,
            rmst_horizon: None,
            reference_group,
            display_metric: None,
        })
    };
    let bonf = MultiplicitySpec { method: curvebook_doc::MultiplicityMethod::Bonferroni, ..MultiplicitySpec::default() };
    let r3_def = run_kind(&sh3, km3_with_ref(None, bonf.clone())).unwrap();
    let r3_ref_a = run_kind(&sh3, km3_with_ref(Some(StableGroupRef::Column { index: 0 }), bonf)).unwrap();
    let pw_def = tab_by_id(&r3_def, "survival-pairwise");
    let pw_ref = tab_by_id(&r3_ref_a, "survival-pairwise");
    assert_eq!(pw_ref.row_labels, vec!["ArmB vs. ArmA", "ArmC vs. ArmA", "ArmB vs. ArmC"]);
    let hr_def_ab = cell_num(&pw_def.rows[0][3]);
    let hr_ref_ba = cell_num(&pw_ref.rows[0][3]);
    assert!((hr_ref_ba - 1.0 / hr_def_ab).abs() < 1e-12, "3-cohort AllPairs must invert HR when reference is ArmA");

    // 3+ cohorts vs-control: reference_group drives control_column consistently.
    let vs_ctrl = MultiplicitySpec {
        method: curvebook_doc::MultiplicityMethod::Dunnett { control_column: 2 },
        control_column: Some(2),
        ..MultiplicitySpec::default()
    };
    let r3_ctrl = run_kind(&sh3, km3_with_ref(Some(StableGroupRef::Column { index: 0 }), vs_ctrl)).unwrap();
    let pw_ctrl = tab_by_id(&r3_ctrl, "survival-pairwise");
    assert_eq!(pw_ctrl.row_labels, vec!["ArmB vs. ArmA", "ArmC vs. ArmA"]);
}

#[test]
fn km_schedule_reports_censored_greenwood_se_and_all_four_orientations_preserving_invariants() {
    use curvebook_doc::{CiBound, MultiplicitySpec, SurvivalDisplayMetric};
    use curvebook_testkit::oracle::CaseFile;

    let oracles = CaseFile::from_json_str(
        "crates/stats-survival/tests/oracles/km_boundary_and_interior.json",
        include_str!("../oracles/km_boundary_and_interior.json"),
    )
    .expect("valid R survfit KM boundary/interior oracle");
    let cid = "km_leading_censor_ties_and_final_zero_ci95";
    let case = oracles.case(cid).expect("oracle case");
    let times = case.input_f64_vec(&oracles.file, "times").expect("times");
    let events: Vec<bool> =
        case.input_value(&oracles.file, "events").expect("events").as_array().expect("array").iter().map(|v| v.as_bool().expect("bool")).collect();
    let pairs: Vec<(f64, bool)> = times.iter().copied().zip(events.iter().copied()).collect();
    let get_vec = |name: &str| -> Vec<f64> {
        let curvebook_testkit::oracle::ExpectedValue::FloatVec(vs) = &case.assertion(&oracles.file, name).expect(name).expected else {
            panic!("expected FloatVec for {name}");
        };
        vs.iter()
            .map(|e| match e {
                curvebook_testkit::oracle::FloatElement::Finite(v) => *v,
                other => panic!("expected finite oracle float for {name}, got {other:?}"),
            })
            .collect()
    };
    let exp_surv = get_vec("interior_survival");
    let exp_se = get_vec("interior_greenwood_se");
    let exp_lo = get_vec("interior_loglog_lower");
    let exp_hi = get_vec("interior_loglog_upper");

    let arm_b: Vec<(f64, bool)> = pairs.iter().map(|&(t, e)| (t + 2.0, e)).collect();
    let sheet = survival_sheet("km-sc-a6-2arm", &[("ArmA", &pairs), ("ArmB", &arm_b)]);

    let km_with_metric = |metric: Option<SurvivalDisplayMetric>| {
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
            log_rank_mantel_cox: true,
            gehan_breslow_wilcoxon: false,
            trend_test: false,
            asymmetrical_greenwood_ci: true,
            multiplicity: MultiplicitySpec::default(),
            mv_time_column: None,
            mv_status_column: None,
            mv_group_column: None,
            event_code: None,
            censored_code: None,
            status_codes: None,
            treat_other_as: Default::default(),
            ratio_median_ci: false,
            mv_status_columns: Vec::new(),
            mv_group_columns: Vec::new(),
            compute_rmst: false,
            rmst_horizon: None,
            reference_group: None,
            display_metric: metric,
        })
    };

    let base = run_kind(&sheet, km_with_metric(None)).expect("default FractionSurvival KM");
    let base_chi2 = base.lookup_scalar("Log-rank chi-square", None).expect("chi2");
    let base_hr = base.lookup_scalar("Hazard ratio (log-rank)", None).expect("hr");
    let base_med_a = base.lookup_scalar("Median survival (ArmA)", None).expect("med a");
    let base_curves = base.fitted_curves.clone();

    for (metric, opt, expected_val_hdr, expected_se_hdr) in [
        (SurvivalDisplayMetric::FractionSurvival, None, "Survival", "Greenwood SE"),
        (SurvivalDisplayMetric::PercentSurvival, Some(SurvivalDisplayMetric::PercentSurvival), "Survival (%)", "Greenwood SE (%)"),
        (SurvivalDisplayMetric::FractionCumulativeEvent, Some(SurvivalDisplayMetric::FractionCumulativeEvent), "Cumulative event", "Greenwood SE"),
        (
            SurvivalDisplayMetric::PercentCumulativeEvent,
            Some(SurvivalDisplayMetric::PercentCumulativeEvent),
            "Cumulative event (%)",
            "Greenwood SE (%)",
        ),
    ] {
        let rs = run_kind(&sheet, km_with_metric(opt)).expect("km metric run");
        // Invariance across display orientation & scale (SC-A6.3).
        assert_eq!(rs.lookup_scalar("Log-rank chi-square", None), Some(base_chi2));
        assert_eq!(rs.lookup_scalar("Hazard ratio (log-rank)", None), Some(base_hr));
        assert_eq!(rs.lookup_scalar("Median survival (ArmA)", None), Some(base_med_a));
        assert_eq!(rs.fitted_curves, base_curves, "raw fitted_curves must stay invariant in [0, 1]");

        let nar = tab_by_id(&rs, "number-at-risk");
        assert_eq!(nar.column_headers[4], expected_val_hdr);
        assert_eq!(nar.column_headers[6], "Censored");
        assert_eq!(nar.column_headers[7], expected_se_hdr);
        assert_eq!(nar.column_headers[5], if metric.is_percent() { "95% CI (%)" } else { "95% CI" });

        // First 10 rows belong to ArmA (`t = 1..=20` with tied event+censor at `t = 6`).
        let arm_a_rows = &nar.rows[0..10];
        // Tied event + censor at t = 6 (row index 3): 11 - 3 = 8 at risk, d=1, c=1 -> next row (t = 8) n_at_risk=6.
        assert_eq!(arm_a_rows[3][1].as_f64(), Some(6.0));
        assert_eq!(arm_a_rows[3][2].as_f64(), Some(8.0));
        assert_eq!(arm_a_rows[3][3].as_f64(), Some(1.0));
        assert_eq!(arm_a_rows[3][6].as_f64(), Some(1.0));
        assert_eq!(arm_a_rows[4][1].as_f64(), Some(8.0));
        assert_eq!(arm_a_rows[4][2].as_f64(), Some(6.0));

        // Boundary rows (S = 1 at row 0, S = 0 at row 9) keep Unavailable CI across ALL 4 modes.
        for b_idx in [0, 9] {
            assert_eq!(
                arm_a_rows[b_idx][5],
                ResultCell::ConfidenceInterval { lower: CiBound::Unavailable, upper: CiBound::Unavailable },
                "metric={metric:?} boundary row {b_idx} must omit CI"
            );
        }

        // Verify all 8 interior steps against independent R survfit oracle (value, Greenwood SE, monotonic CI).
        let scale = metric.scale_factor();
        for i in 0..8 {
            let row = &arm_a_rows[i + 1];
            let got_v = row[4].as_f64().expect("interior probability");
            let want_v = if metric.is_cumulative_event() { (1.0 - exp_surv[i]) * scale } else { exp_surv[i] * scale };
            assert!((got_v - want_v).abs() <= 1e-13 * scale, "metric={metric:?} step {i} val: {got_v} vs {want_v}");

            let got_se = row[7].as_f64().expect("interior Greenwood SE");
            let want_se = exp_se[i] * scale;
            assert!((got_se - want_se).abs() <= 1e-13 * scale, "metric={metric:?} step {i} se: {got_se} vs {want_se}");

            let (want_lo, want_hi) = metric.transform_ci(exp_lo[i], exp_hi[i]);
            match row[5] {
                ResultCell::ConfidenceInterval { lower: CiBound::Finite(lo), upper: CiBound::Finite(hi) } => {
                    assert!((lo - want_lo).abs() <= 1e-13 * scale, "metric={metric:?} step {i} lo: {lo} vs {want_lo}");
                    assert!((hi - want_hi).abs() <= 1e-13 * scale, "metric={metric:?} step {i} hi: {hi} vs {want_hi}");
                }
                ref other => panic!("metric={metric:?} interior step {i} must have finite CI, got {other:?}"),
            }
        }
        if metric != SurvivalDisplayMetric::FractionSurvival {
            assert!(nar.footnotes.iter().any(|f| f.contains(expected_val_hdr) && f.contains("invariant")));
        }
    }
}
