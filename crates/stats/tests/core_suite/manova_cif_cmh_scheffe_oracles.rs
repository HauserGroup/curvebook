//! `D1` R 4.5.2 numerical oracles and degenerate edge-case tests for:
//! - One-way MANOVA (Pillai, Wilks, Hotelling–Lawley, Roy, SSCP H/E, univariate ANOVAs)
//! - Competing-risks Aalen–Johansen CIF + Greenwood/Marubini–Valsecchi SE + Gray's K-sample test
//! - Scheffé (1953) post-hoc comparisons (adjusted P values & simultaneous CIs)
//! - Stratified 2 × 2 × K Cochran–Mantel–Haenszel test, Robins–Breslow–Greenland CI, and
//!   Breslow–Day / Tarone homogeneity test.
//!
//! Reference provenance: `crates/stats/tests/reference/stats_core_and_edge_oracles.R` §3
//! (`survival::survfit`, `survival::survdiff`, Gray 1988 exact finite-sample variance, `stats::aov`).
//! Gray's test size is also checked against Gray (1988, Ann. Statist. 16(3), Section 4, Table 1)
//! by rerunning the paper's null simulation design (`tests/oracles/gray_1988_simulation.json`).

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, CmhSpec, ColumnDesignHint, ColumnTable, CompetingRisksSpec, ContingencyTable, DataSheet, FactorialAnovaSpec,
    FactorialComparisonFamilyMode, GroupedTable, ManovaSpec, MultipleVariablesTable, MultiplicityMethod, MultiplicitySpec, OneWayAnovaSpec,
    OneWayMethod, SheetId, SubcolumnMode, SurvivalTable, TableArchetype, VariableRole,
};
use curvebook_math::ConfidenceLevel;
use curvebook_math::rng::DeterministicRng;
use curvebook_stats::categorical::{CmhStratum, cochran_mantel_haenszel};
use curvebook_stats::competing_risks::{CompetingRiskObservation, CompetingRiskStatus, aalen_johansen_cif, gray_k_sample_test};
use curvebook_stats::manova::one_way_manova;
use curvebook_stats::multiplicity::{GroupComparisonInput, compare_groups_pairwise_with_confidence};
use curvebook_stats::{StatsError, run_analysis};
use curvebook_testkit::assert_close;
use curvebook_testkit::oracle::CaseFile;

fn load_manova_cmh_cif_oracles() -> CaseFile {
    CaseFile::from_json_str("crates/stats/tests/oracles/manova_cmh_cif_oracles.json", include_str!("../oracles/manova_cmh_cif_oracles.json"))
        .expect("valid R 4.6.1 MANOVA/CMH/CIF oracle case file")
}

fn load_manova_cmh_cif_legacy_oracles() -> CaseFile {
    CaseFile::from_json_str("crates/stats/tests/oracles/manova_cmh_cif.json", include_str!("../oracles/manova_cmh_cif.json"))
        .expect("valid legacy R 4.5.2 MANOVA/CMH/CIF oracle case file")
}

// ============================================================================
// 1. One-Way MANOVA — R 4.5.2 `summary(manova(Y ~ g), test = ...)` oracles
// ============================================================================

#[test]
fn manova_3group_3response_matches_r_4_5_2_all_four_tests() {
    let oracles = load_manova_cmh_cif_oracles();
    let case_id = "manova_3group_3response";
    let case = oracles.case(case_id).unwrap();
    let groups = case.input_str_vec(&oracles.file, "groups").unwrap();
    let y1 = case.input_f64_vec(&oracles.file, "y1").unwrap();
    let y2 = case.input_f64_vec(&oracles.file, "y2").unwrap();
    let y3 = case.input_f64_vec(&oracles.file, "y3").unwrap();
    let obs: Vec<Vec<f64>> = (0..groups.len()).map(|i| vec![y1[i], y2[i], y3[i]]).collect();
    let names = vec![String::from("Y1"), String::from("Y2"), String::from("Y3")];

    let res = one_way_manova(&groups, &obs, &names, None).expect("MANOVA succeeds");
    assert_eq!(res.n_observations, 15);
    assert_eq!(res.n_groups, 3);
    assert_eq!(res.n_responses, 3);
    assert_eq!(res.df_hypothesis, 2.0);
    assert_eq!(res.df_error, 12.0);
    assert!(res.wilks.is_exact);

    oracles.assert_case(
        case_id,
        &[
            ("pillai_stat", res.pillai.statistic.into()),
            ("pillai_f", res.pillai.approx_f.into()),
            ("pillai_df1", res.pillai.num_df.into()),
            ("pillai_df2", res.pillai.den_df.into()),
            ("pillai_p", res.pillai.p_value.into()),
            ("wilks_stat", res.wilks.statistic.into()),
            ("wilks_f", res.wilks.approx_f.into()),
            ("wilks_df1", res.wilks.num_df.into()),
            ("wilks_df2", res.wilks.den_df.into()),
            ("wilks_p", res.wilks.p_value.into()),
            ("hl_stat", res.hotelling_lawley.statistic.into()),
            ("hl_f", res.hotelling_lawley.approx_f.into()),
            ("hl_df1", res.hotelling_lawley.num_df.into()),
            ("hl_df2", res.hotelling_lawley.den_df.into()),
            ("hl_p", res.hotelling_lawley.p_value.into()),
            ("roy_stat", res.roy.statistic.into()),
            ("roy_f", res.roy.approx_f.into()),
            ("roy_df1", res.roy.num_df.into()),
            ("roy_df2", res.roy.den_df.into()),
            ("roy_p", res.roy.p_value.into()),
            ("univar_y1_ss_between", res.univariate[0].ss_between.into()),
            ("univar_y1_ss_within", res.univariate[0].ss_within.into()),
            ("univar_y1_f", res.univariate[0].f_statistic.into()),
            ("univar_y1_p", res.univariate[0].p_value.into()),
            ("univar_y2_f", res.univariate[1].f_statistic.into()),
            ("univar_y2_p", res.univariate[1].p_value.into()),
            ("univar_y3_f", res.univariate[2].f_statistic.into()),
            ("univar_y3_p", res.univariate[2].p_value.into()),
        ],
    );

    // End-to-end ResultSheet dispatch on MultipleVariablesTable.
    let mut mv = MultipleVariablesTable::new(4, 15).unwrap();
    mv.variables[0].title = String::from("Group");
    mv.variables[0].lock_role(VariableRole::Categorical);
    mv.variables[1].title = String::from("Y1");
    mv.variables[2].title = String::from("Y2");
    mv.variables[3].title = String::from("Y3");
    for r in 0..15 {
        mv.variables[0].cells[r] = Cell::text(&groups[r]);
        mv.variables[1].cells[r] = Cell::number(y1[r]);
        mv.variables[2].cells[r] = Cell::number(y2[r]);
        mv.variables[3].cells[r] = Cell::number(y3[r]);
    }
    let ds = DataSheet::new(SheetId::new("mv-manova"), "MANOVA Data", TableArchetype::MultipleVariables(mv)).unwrap();
    let spec = AnalysisSpec::new(SheetId::new("res-manova"), ds.id.clone(), AnalysisKind::Manova(ManovaSpec::default())).unwrap();
    let rs = run_analysis(&ds, &spec).expect("run_analysis MANOVA");
    assert_eq!(rs.tabs.len(), 5);
    oracles.assert_assertion(case_id, "wilks_stat", rs.scalars.iter().find(|s| s.key == "Wilks' Lambda").unwrap().value);
}

#[test]
fn manova_two_group_all_four_f_match_hotelling_t2_and_edge_cases_error_cleanly() {
    let oracles = load_manova_cmh_cif_oracles();
    let case_id = "manova_2group_2response_hotelling_t2";
    let case = oracles.case(case_id).unwrap();
    let groups = case.input_str_vec(&oracles.file, "groups").unwrap();
    let y1 = case.input_f64_vec(&oracles.file, "y1").unwrap();
    let y2 = case.input_f64_vec(&oracles.file, "y2").unwrap();
    let obs: Vec<Vec<f64>> = (0..groups.len()).map(|i| vec![y1[i], y2[i]]).collect();
    let names = vec![String::from("Y1"), String::from("Y2")];
    let res = one_way_manova(&groups, &obs, &names, None).unwrap();
    // When s = 1, all four F statistics and p-values are mathematically identical (Hotelling's T^2).
    for tst in [&res.pillai, &res.wilks, &res.hotelling_lawley, &res.roy] {
        oracles.assert_case(case_id, &[("approx_f", tst.approx_f.into()), ("p_value", tst.p_value.into())]);
        assert!(tst.is_exact);
    }

    // Degenerate edge cases: NaN, empty, collinear E, insufficient df, single group.
    assert!(matches!(one_way_manova(&[], &[], &names, None), Err(StatsError::EmptyInput)));
    let mut bad_nan = obs.clone();
    bad_nan[0][0] = f64::NAN;
    assert!(matches!(one_way_manova(&groups, &bad_nan, &names, None), Err(StatsError::InvalidParameter { .. })));

    let collinear: Vec<Vec<f64>> = obs.iter().map(|r| vec![r[0], 2.0 * r[0]]).collect();
    assert!(matches!(one_way_manova(&groups, &collinear, &names, None), Err(StatsError::ZeroVariance { .. })));

    let one_group = vec![String::from("Only"); 10];
    assert!(matches!(one_way_manova(&one_group, &obs, &names, None), Err(StatsError::InsufficientSampleSize { .. })));
}

// ============================================================================
// 2. Scheffé (1953) Post-Hoc Comparisons — R 4.5.2 oracle
// ============================================================================

#[test]
fn scheffe_post_hoc_matches_r_4_5_2_p_values_and_simultaneous_cis() {
    let oracles = load_manova_cmh_cif_oracles();
    let case_id = "scheffe_one_way_unbalanced_4group";
    let case = oracles.case(case_id).unwrap();
    let g1 = case.input_f64_vec(&oracles.file, "g1").unwrap();
    let g2 = case.input_f64_vec(&oracles.file, "g2").unwrap();
    let g3 = case.input_f64_vec(&oracles.file, "g3").unwrap();
    let g4 = case.input_f64_vec(&oracles.file, "g4").unwrap();

    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 4, 6).unwrap();
    for (ci, (title, data)) in [("G1", g1.as_slice()), ("G2", g2.as_slice()), ("G3", g3.as_slice()), ("G4", g4.as_slice())].into_iter().enumerate() {
        col.data_sets[ci].title = String::from(title);
        for (ri, &v) in data.iter().enumerate() {
            col.data_sets[ci].cells[ri][0] = Cell::number(v);
        }
    }
    let ds = DataSheet::new(SheetId::new("col-scheffe"), "Scheffe", TableArchetype::Column(col)).unwrap();
    let spec = AnalysisSpec::new(
        SheetId::new("res-scheffe"),
        ds.id.clone(),
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::OrdinaryAnova,
            multiplicity: MultiplicitySpec {
                method: MultiplicityMethod::Scheffe,
                threshold: 0.05,
                report_confidence_intervals: true,
                ..Default::default()
            },
            ..OneWayAnovaSpec::default()
        }),
    )
    .unwrap();
    let rs = run_analysis(&ds, &spec).expect("OneWayAnova with Scheffe");
    assert_eq!(rs.pairwise_comparisons.len(), 6);

    let groups = vec![
        GroupComparisonInput { index: 0, label: "G1".into(), n: 5.0, mean: 11.0, sd: 0.790_569_415_042_094_9 },
        GroupComparisonInput { index: 1, label: "G2".into(), n: 4.0, mean: 12.75, sd: 0.645_497_224_367_902_8 },
        GroupComparisonInput { index: 2, label: "G3".into(), n: 6.0, mean: 15.416_666_666_666_666, sd: 0.735_980_072_193_987_2 },
        GroupComparisonInput { index: 3, label: "G4".into(), n: 5.0, mean: 20.0, sd: 0.790_569_415_042_094_9 },
    ];
    let mse = 0.559_895_833_333_333_4;
    let df_e = 16.0;
    let mspec = MultiplicitySpec { method: MultiplicityMethod::Scheffe, threshold: 0.05, report_confidence_intervals: true, ..Default::default() };
    let dets = compare_groups_pairwise_with_confidence(&groups, mse, df_e, &mspec, ConfidenceLevel::DEFAULT_95).unwrap();

    let (lo0, hi0) = dets[0].ci.unwrap();
    assert!(dets[0].significant);
    oracles.assert_case(
        case_id,
        &[
            ("g1_g2_diff", dets[0].mean_diff.into()),
            ("g1_g2_p", dets[0].adjusted_p_or_q.into()),
            ("g1_g2_ci_lo", lo0.into()),
            ("g1_g2_ci_hi", hi0.into()),
            ("g1_g3_p", dets[1].adjusted_p_or_q.into()),
            ("g2_g3_p", dets[3].adjusted_p_or_q.into()),
            ("g3_g4_p", dets[5].adjusted_p_or_q.into()),
        ],
    );
    oracles.assert_assertion(case_id, "g1_g2_p", rs.pairwise_comparisons[0].raw_p_or_q);
}

// ============================================================================
// 3. Competing-Risks Aalen–Johansen CIF & Gray's K-Sample Test — R 4.5.2 oracle
// ============================================================================

#[test]
fn competing_risks_cif_and_gray_test_match_r_4_5_2() {
    let oracles = load_manova_cmh_cif_oracles();
    let legacy = load_manova_cmh_cif_legacy_oracles();
    let mk = |t: f64, s: usize| CompetingRiskObservation {
        time: t,
        status: match s {
            1 => CompetingRiskStatus::PrimaryEvent,
            2 => CompetingRiskStatus::CompetingEvent,
            _ => CompetingRiskStatus::Censored,
        },
    };
    let cif_case = oracles.case("cif_aalen_johansen_two_arm").unwrap();
    let arm_a: Vec<_> = cif_case
        .input_f64_vec(&oracles.file, "arm_a_time")
        .unwrap()
        .into_iter()
        .zip(cif_case.input_usize_vec(&oracles.file, "arm_a_status").unwrap())
        .map(|(t, s)| mk(t, s))
        .collect();
    let arm_b: Vec<_> = cif_case
        .input_f64_vec(&oracles.file, "arm_b_time")
        .unwrap()
        .into_iter()
        .zip(cif_case.input_usize_vec(&oracles.file, "arm_b_status").unwrap())
        .map(|(t, s)| mk(t, s))
        .collect();

    let cif_a = aalen_johansen_cif("ArmA", &arm_a, ConfidenceLevel::DEFAULT_95, true).unwrap();
    let cif_b = aalen_johansen_cif("ArmB", &arm_b, ConfidenceLevel::DEFAULT_95, true).unwrap();

    oracles.assert_case(
        "cif_aalen_johansen_two_arm",
        &[
            ("arm_a_cif_primary", cif_a.final_cif_primary.into()),
            ("arm_a_se_primary", cif_a.steps.last().unwrap().se_primary.into()),
            ("arm_a_cif_competing", cif_a.final_cif_competing.into()),
            ("arm_a_se_competing", cif_a.steps.last().unwrap().se_competing.into()),
            ("arm_b_cif_primary", cif_b.final_cif_primary.into()),
            ("arm_b_se_primary", cif_b.steps.last().unwrap().se_primary.into()),
            ("arm_b_cif_competing", cif_b.final_cif_competing.into()),
            ("arm_b_se_competing", cif_b.steps.last().unwrap().se_competing.into()),
        ],
    );

    // Identity: S(t) + I1(t) + I2(t) == 1 at every time step.
    for step in cif_a.steps.iter().chain(cif_b.steps.iter()) {
        assert_close(step.overall_survival + step.cif_primary + step.cif_competing, 1.0, 1e-13, "S + I1 + I2 == 1");
        assert!(step.ci_primary_lower <= step.cif_primary + 1e-12 && step.cif_primary <= step.ci_primary_upper + 1e-12);
    }

    let groups = vec![(String::from("ArmA"), arm_a.clone()), (String::from("ArmB"), arm_b.clone())];
    let gp = gray_k_sample_test(&groups, CompetingRiskStatus::PrimaryEvent, 0.0).unwrap();
    let gc = gray_k_sample_test(&groups, CompetingRiskStatus::CompetingEvent, 0.0).unwrap();
    let gp_rho1 = gray_k_sample_test(&groups, CompetingRiskStatus::PrimaryEvent, 1.0).unwrap();
    legacy.assert_case(
        "gray_k_sample_competing_risks_two_arm",
        &[
            ("primary_rho0_chi2", gp.chi_square.into()),
            ("primary_rho0_df", gp.df.into()),
            ("primary_rho0_p", gp.p_value.into()),
            ("competing_rho0_chi2", gc.chi_square.into()),
            ("competing_rho0_p", gc.p_value.into()),
            ("primary_rho1_df", gp_rho1.df.into()),
            ("primary_rho1_chi2", gp_rho1.chi_square.into()),
            ("primary_rho1_p", gp_rho1.p_value.into()),
        ],
    );

    // No-competing-risks identity: Gray(rho=0) == Mantel-Cox log-rank (`survival::survdiff(rho=0)`)
    // and Gray(rho=1) == Peto & Peto / Harrington-Fleming weighted log-rank (`survival::survdiff(rho=1)`).
    let sd_case = oracles.case("gray_no_competing_matches_survdiff").unwrap();
    let g_km1: Vec<_> = sd_case
        .input_f64_vec(&oracles.file, "g1_time")
        .unwrap()
        .into_iter()
        .zip(sd_case.input_usize_vec(&oracles.file, "g1_status").unwrap())
        .map(|(t, s)| mk(t, s))
        .collect();
    let g_km2: Vec<_> = sd_case
        .input_f64_vec(&oracles.file, "g2_time")
        .unwrap()
        .into_iter()
        .zip(sd_case.input_usize_vec(&oracles.file, "g2_status").unwrap())
        .map(|(t, s)| mk(t, s))
        .collect();
    let g_km3: Vec<_> = sd_case
        .input_f64_vec(&oracles.file, "g3_time")
        .unwrap()
        .into_iter()
        .zip(sd_case.input_usize_vec(&oracles.file, "g3_status").unwrap())
        .map(|(t, s)| mk(t, s))
        .collect();
    let no_cr_groups = [(String::from("1"), g_km1), (String::from("2"), g_km2), (String::from("3"), g_km3)];
    let gray_no_cr = gray_k_sample_test(&no_cr_groups, CompetingRiskStatus::PrimaryEvent, 0.0).unwrap();
    let gray_no_cr_rho1 = gray_k_sample_test(&no_cr_groups, CompetingRiskStatus::PrimaryEvent, 1.0).unwrap();
    let gray_no_cr_rho_neg1 = gray_k_sample_test(&no_cr_groups, CompetingRiskStatus::PrimaryEvent, -1.0).unwrap();
    oracles.assert_case(
        "gray_no_competing_matches_survdiff",
        &[
            ("rho0_chi2", gray_no_cr.chi_square.into()),
            ("rho0_p", gray_no_cr.p_value.into()),
            ("rho0_df", gray_no_cr.df.into()),
            ("rho1_chi2", gray_no_cr_rho1.chi_square.into()),
            ("rho1_p", gray_no_cr_rho1.p_value.into()),
            ("rho_neg1_chi2", gray_no_cr_rho_neg1.chi_square.into()),
            ("rho_neg1_p", gray_no_cr_rho_neg1.p_value.into()),
        ],
    );

    // End-to-end SurvivalTable dispatch with status codes 0, 1, 2.
    let mut surv = SurvivalTable::new(2, 8).unwrap();
    surv.cohorts[0].title = String::from("ArmA");
    surv.cohorts[1].title = String::from("ArmB");
    let times_a = [1., 2., 2., 3., 4., 5., 6., 8.];
    let codes_a = [1., 1., 2., 0., 1., 2., 1., 0.];
    let codes_b = [2., 2., 1., 0., 2., 1., 2., 0.];
    for r in 0..8 {
        surv.times[r] = Cell::number(times_a[r]);
        surv.cohorts[0].cells[r][0] = Cell::number(codes_a[r]);
        surv.cohorts[1].cells[r][0] = Cell::number(codes_b[r]);
    }
    let ds = DataSheet::new(SheetId::new("surv-cr"), "CR Survival", TableArchetype::Survival(surv)).unwrap();
    let spec = AnalysisSpec::new(SheetId::new("res-cr"), ds.id.clone(), AnalysisKind::CompetingRisks(CompetingRisksSpec::default())).unwrap();
    let rs = run_analysis(&ds, &spec).expect("run_analysis CompetingRisks");
    assert!(rs.tabs.iter().any(|t| t.id == "cr-gray-test"));
    assert_eq!(rs.fitted_curves.len(), 2);

    // End-to-end MultipleVariablesTable dispatch with explicit Time, Status, Group roles.
    let mut mv_cr = MultipleVariablesTable::new(3, 16).unwrap();
    mv_cr.variables[0].title = String::from("Time");
    mv_cr.variables[1].title = String::from("Status");
    mv_cr.variables[2].title = String::from("Arm");
    mv_cr.variables[2].lock_role(VariableRole::Categorical);
    for (r, (arm_lbl, obs)) in arm_a.iter().map(|o| ("ArmA", o)).chain(arm_b.iter().map(|o| ("ArmB", o))).enumerate() {
        let code = match obs.status {
            CompetingRiskStatus::Censored => 0.0,
            CompetingRiskStatus::PrimaryEvent => 1.0,
            CompetingRiskStatus::CompetingEvent => 2.0,
        };
        mv_cr.variables[0].cells[r] = Cell::number(obs.time);
        mv_cr.variables[1].cells[r] = Cell::number(code);
        mv_cr.variables[2].cells[r] = Cell::text(arm_lbl);
    }
    let ds_mv_cr = DataSheet::new(SheetId::new("mv-cr"), "MV CR", TableArchetype::MultipleVariables(mv_cr)).unwrap();
    let spec_mv_cr = AnalysisSpec::new(
        SheetId::new("res-mv-cr"),
        ds_mv_cr.id.clone(),
        AnalysisKind::CompetingRisks(CompetingRisksSpec {
            time_column: Some(0),
            status_column: Some(1),
            group_column: Some(2),
            ..CompetingRisksSpec::default()
        }),
    )
    .unwrap();
    let rs_mv_cr = run_analysis(&ds_mv_cr, &spec_mv_cr).expect("run_analysis CompetingRisks on MV");
    assert_eq!(rs_mv_cr.fitted_curves.len(), 2);
    legacy.assert_assertion(
        "gray_k_sample_competing_risks_two_arm",
        "primary_rho0_chi2",
        rs_mv_cr.lookup_scalar("Gray test chi-square", None).unwrap(),
    );

    // Degenerate edge cases: empty, negative time, NaN time, non-finite rho. Negative rho is valid
    // (Gray 1988, eq. 3.2: more weight on later differences).
    assert!(matches!(aalen_johansen_cif("empty", &[], ConfidenceLevel::DEFAULT_95, true), Err(StatsError::EmptyInput)));
    assert!(matches!(aalen_johansen_cif("neg", &[mk(-1.0, 1)], ConfidenceLevel::DEFAULT_95, true), Err(StatsError::InvalidParameter { .. })));
    assert!(matches!(aalen_johansen_cif("nan", &[mk(f64::NAN, 1)], ConfidenceLevel::DEFAULT_95, true), Err(StatsError::InvalidParameter { .. })));
    for bad_rho in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(matches!(gray_k_sample_test(&groups, CompetingRiskStatus::PrimaryEvent, bad_rho), Err(StatsError::InvalidParameter { .. })));
    }
    let late = gray_k_sample_test(&groups, CompetingRiskStatus::PrimaryEvent, -0.5).unwrap();
    assert!(late.chi_square.is_finite() && (0.0..=1.0).contains(&late.p_value), "rho = -0.5 must give a finite test, got {late:?}");
}

// ============================================================================
// 4. Stratified 2 x 2 x K Cochran–Mantel–Haenszel — R 4.5.2 `mantelhaen.test`
// ============================================================================

#[test]
fn cmh_and_breslow_day_tarone_match_r_4_5_2() {
    let oracles = load_manova_cmh_cif_oracles();
    let legacy = load_manova_cmh_cif_legacy_oracles();
    let strata = vec![
        CmhStratum { label: "Center 1".into(), a: 10, b: 15, c: 20, d: 40 },
        CmhStratum { label: "Center 2".into(), a: 18, b: 10, c: 12, d: 25 },
        CmhStratum { label: "Center 3".into(), a: 8, b: 12, c: 14, d: 30 },
    ];
    let res = cochran_mantel_haenszel(&strata, ConfidenceLevel::DEFAULT_95).unwrap();

    assert_eq!(res.n_strata, 3);
    assert_eq!(res.informative_strata, 3);
    assert_eq!(res.total_count, 214);

    let (ci_lo, ci_hi) = res.common_or_ci.unwrap();
    oracles.assert_case(
        "cmh_2x2x3_mantelhaen",
        &[
            ("chi2_corrected", res.cmh_chi2_corrected.into()),
            ("p_corrected", res.cmh_p_corrected.into()),
            ("chi2_uncorrected", res.cmh_chi2_uncorrected.into()),
            ("p_uncorrected", res.cmh_p_uncorrected.into()),
            ("common_or", res.common_or.unwrap().into()),
            ("common_or_ci_lo", ci_lo.into()),
            ("common_or_ci_hi", ci_hi.into()),
        ],
    );
    legacy.assert_case(
        "cmh_breslow_day_tarone_homogeneity",
        &[
            ("breslow_day_chi2", res.breslow_day_chi2.unwrap().into()),
            ("breslow_day_tarone_chi2", res.breslow_day_tarone_chi2.unwrap().into()),
            ("breslow_day_df", res.breslow_day_df.unwrap().into()),
            ("breslow_day_tarone_p", res.breslow_day_tarone_p.unwrap().into()),
        ],
    );

    // End-to-end ContingencyTable (K rows x 4 columns [a, b, c, d]) dispatch.
    let mut ct = ContingencyTable::new(4, 3).unwrap();
    ct.row_titles = vec!["Center 1".into(), "Center 2".into(), "Center 3".into()];
    let rows = [[10., 15., 20., 40.], [18., 10., 12., 25.], [8., 12., 14., 30.]];
    for (r, vals) in rows.iter().enumerate() {
        for (c, &v) in vals.iter().enumerate() {
            ct.data_sets[c].cells[r][0] = Cell::number(v);
        }
    }
    let ds = DataSheet::new(SheetId::new("ct-cmh"), "CMH Strata", TableArchetype::Contingency(ct)).unwrap();
    let spec = AnalysisSpec::new(SheetId::new("res-cmh"), ds.id.clone(), AnalysisKind::CochranMantelHaenszel(CmhSpec::default())).unwrap();
    let rs = run_analysis(&ds, &spec).expect("run_analysis CMH on Contingency");
    oracles.assert_assertion("cmh_2x2x3_mantelhaen", "common_or", rs.scalars.iter().find(|s| s.key == "Common OR (Mantel-Haenszel)").unwrap().value);

    // Degenerate edge cases: empty, zero-variance strata.
    assert!(matches!(cochran_mantel_haenszel(&[], ConfidenceLevel::DEFAULT_95), Err(StatsError::EmptyInput)));
    let zero_var = vec![CmhStratum { label: "Zero".into(), a: 5, b: 0, c: 0, d: 0 }];
    assert!(matches!(cochran_mantel_haenszel(&zero_var, ConfidenceLevel::DEFAULT_95), Err(StatsError::ZeroVariance { .. })));
}

#[test]
fn cmh_mv_excluded_third_level_does_not_corrupt_active_levels() {
    // Same 3 strata as the R 4.5.2 oracle above, plus row 0 containing an excluded 3rd-level
    // typo in exposure and row 1 containing an incomplete 3rd-level outcome (missing stratum).
    let raw_rows: &[(&str, &str, &str, Option<f64>, bool)] = &[
        ("TypoExposed", "Case", "Center 1", Some(99.0), true),
        ("Exposed", "TypoOutcome", "", Some(50.0), false),
        ("Exposed", "Case", "Center 1", Some(10.0), false),
        ("Exposed", "Control", "Center 1", Some(15.0), false),
        ("Unexposed", "Case", "Center 1", Some(20.0), false),
        ("Unexposed", "Control", "Center 1", Some(40.0), false),
        ("Exposed", "Case", "Center 2", Some(18.0), false),
        ("Exposed", "Control", "Center 2", Some(10.0), false),
        ("Unexposed", "Case", "Center 2", Some(12.0), false),
        ("Unexposed", "Control", "Center 2", Some(25.0), false),
        ("Exposed", "Case", "Center 3", Some(8.0), false),
        ("Exposed", "Control", "Center 3", Some(12.0), false),
        ("Unexposed", "Case", "Center 3", Some(14.0), false),
        ("Unexposed", "Control", "Center 3", Some(30.0), false),
    ];

    let mut mv = MultipleVariablesTable::new(4, raw_rows.len()).unwrap();
    mv.variables[0].title = String::from("Exposure");
    mv.variables[0].lock_role(VariableRole::Categorical);
    mv.variables[1].title = String::from("Outcome");
    mv.variables[1].lock_role(VariableRole::Categorical);
    mv.variables[2].title = String::from("Stratum");
    mv.variables[2].lock_role(VariableRole::Categorical);
    mv.variables[3].title = String::from("Count");
    for (r, &(exp, out, strat, cnt, excl)) in raw_rows.iter().enumerate() {
        let mut c0 = Cell::text(exp);
        c0.excluded = excl;
        mv.variables[0].cells[r] = c0;
        mv.variables[1].cells[r] = Cell::text(out);
        if !strat.is_empty() {
            mv.variables[2].cells[r] = Cell::text(strat);
        }
        if let Some(v) = cnt {
            mv.variables[3].cells[r] = Cell::number(v);
        }
    }

    let ds = DataSheet::new(SheetId::new("mv-cmh-excl"), "CMH Excluded", TableArchetype::MultipleVariables(mv)).unwrap();
    let spec = AnalysisSpec::new(SheetId::new("res-cmh-excl"), ds.id.clone(), AnalysisKind::CochranMantelHaenszel(CmhSpec::default())).unwrap();
    let rs = run_analysis(&ds, &spec).expect("excluded/incomplete 3rd-level rows must not fail or corrupt CMH levels");
    let oracles = load_manova_cmh_cif_oracles();
    oracles.assert_assertion("cmh_2x2x3_mantelhaen", "common_or", rs.scalars.iter().find(|s| s.key == "Common OR (Mantel-Haenszel)").unwrap().value);
    oracles.assert_assertion(
        "cmh_2x2x3_mantelhaen",
        "chi2_corrected",
        rs.scalars.iter().find(|s| s.key == "CMH chi-square (continuity-corrected)").unwrap().value,
    );
    assert_close(rs.scalars.iter().find(|s| s.key == "Total N").unwrap().value, 214.0, 1e-12, "MV CMH Total N");
}

#[test]
fn manova_boundary_df_e_equals_p_omits_nonpositive_hl_den_df_scalar() {
    // g = 3, p = 2, N = 5 => df_h = 2, df_e = 2 == p, s = 2: Hotelling-Lawley den_df <= 0.
    let mut mv = MultipleVariablesTable::new(3, 5).unwrap();
    mv.variables[0].title = String::from("Group");
    mv.variables[0].lock_role(VariableRole::Categorical);
    mv.variables[1].title = String::from("Y1");
    mv.variables[2].title = String::from("Y2");
    let rows = [("A", 1.0, 2.0), ("A", 2.0, 4.5), ("B", 5.0, 1.0), ("B", 6.5, 2.0), ("C", 9.0, 7.0)];
    for (r, &(g, y1, y2)) in rows.iter().enumerate() {
        mv.variables[0].cells[r] = Cell::text(g);
        mv.variables[1].cells[r] = Cell::number(y1);
        mv.variables[2].cells[r] = Cell::number(y2);
    }
    let ds = DataSheet::new(SheetId::new("mv-manova-bd"), "MANOVA Boundary", TableArchetype::MultipleVariables(mv)).unwrap();
    let spec = AnalysisSpec::new(SheetId::new("res-manova-bd"), ds.id.clone(), AnalysisKind::Manova(ManovaSpec::default())).unwrap();
    let rs = run_analysis(&ds, &spec).expect("boundary df_e == p MANOVA succeeds");
    assert!(rs.scalars.iter().any(|s| s.key == "Hotelling-Lawley trace"));
    assert!(
        rs.scalars.iter().all(|s| s.key != "Hotelling-Lawley den df" && s.key != "Hotelling-Lawley F" && s.key != "Hotelling-Lawley P"),
        "non-positive Hotelling-Lawley den_df and NaN F/P must not be published as scalars: {:?}",
        rs.scalars
    );
    assert!(rs.scalars.iter().any(|s| s.key == "Pillai F" && s.value.is_finite()));
    assert!(rs.scalars.iter().any(|s| s.key == "Wilks F" && s.value.is_finite()));
}

#[test]
fn scheffe_honors_selected_pairs_and_control_column_on_rm_welch_and_factorial() {
    // 1. RM non-sphericity (4 conditions, 6 subjects) with selected_pairs & control_column.
    let mut rm_col = ColumnTable::new(ColumnDesignHint::PairedRepeatedMeasures, 4, 6).unwrap();
    let rm_data = [
        [10.0, 10.8, 11.2, 9.6, 10.4, 11.0],
        [13.0, 13.4, 14.2, 12.1, 13.8, 14.0],
        [16.2, 15.8, 17.1, 15.0, 16.5, 16.8],
        [20.5, 21.0, 22.1, 19.8, 21.4, 20.9],
    ];
    for (ci, vals) in rm_data.iter().enumerate() {
        rm_col.data_sets[ci].title = format!("T{ci}");
        for (ri, &v) in vals.iter().enumerate() {
            rm_col.data_sets[ci].cells[ri][0] = Cell::number(v);
        }
    }
    let rm_ds = DataSheet::new(SheetId::new("col-rm-sch"), "RM Scheffe", TableArchetype::Column(rm_col)).unwrap();

    // All pairs vs single selected_pair (0, 1): adjusted p & CIs must match exact R Scheffé (df1 = k - 1 = 3, NOT 1).
    let run_rm_gg = |mult: MultiplicitySpec, gg: bool| {
        let spec = AnalysisSpec::new(
            SheetId::new("res-rm-sch"),
            rm_ds.id.clone(),
            AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                method: OneWayMethod::RepeatedMeasures { geisser_greenhouse: gg },
                multiplicity: mult,
                ..OneWayAnovaSpec::default()
            }),
        )
        .unwrap();
        run_analysis(&rm_ds, &spec).expect("RM Scheffe")
    };
    let rs_rm_all =
        run_rm_gg(MultiplicitySpec { method: MultiplicityMethod::Scheffe, report_confidence_intervals: true, ..Default::default() }, true);
    let rs_rm_sel =
        run_rm_gg(MultiplicitySpec { method: MultiplicityMethod::Scheffe, selected_pairs: Some(vec![(0, 1)]), ..Default::default() }, true);
    let rs_rm_ctrl = run_rm_gg(MultiplicitySpec { method: MultiplicityMethod::Scheffe, control_column: Some(0), ..Default::default() }, true);
    assert_eq!(rs_rm_all.pairwise_comparisons.len(), 6);
    assert_eq!(rs_rm_sel.pairwise_comparisons.len(), 1, "RM non-sphericity Scheffe must honor selected_pairs");
    assert_eq!(rs_rm_ctrl.pairwise_comparisons.len(), 3, "RM non-sphericity Scheffe must honor control_column");
    let oracles = load_manova_cmh_cif_oracles();
    let sch_case_id = "scheffe_rm_welch_factorial";
    let p_all_01 = rs_rm_all.pairwise_comparisons.iter().find(|p| p.group_a == 0 && p.group_b == 1).unwrap().raw_p_or_q;
    oracles.assert_assertion(sch_case_id, "rm_gg_t0_t1_p", p_all_01);
    assert_close(rs_rm_sel.pairwise_comparisons[0].raw_p_or_q, p_all_01, 1e-12, "RM selected_pairs Scheffe keeps df1 = k - 1");
    let mc_rm_gg = rs_rm_all.tabs.iter().find(|t| t.id == "multiple-comparisons").unwrap();
    let (curvebook_doc::ResultCell::ConfidenceInterval {
        lower: curvebook_doc::CiBound::Finite(gg_lo),
        upper: curvebook_doc::CiBound::Finite(gg_hi),
    },) = (&mc_rm_gg.rows[0][6],)
    else {
        panic!("expected RM GG Scheffe CI");
    };
    oracles.assert_assertion(sch_case_id, "rm_gg_t0_t1_ci_lo", *gg_lo);
    oracles.assert_assertion(sch_case_id, "rm_gg_t0_t1_ci_hi", *gg_hi);

    // Also check sphericity-assumed RM Scheffé against R `aov` residual stratum (df2 = 15)
    let rs_rm_sph =
        run_rm_gg(MultiplicitySpec { method: MultiplicityMethod::Scheffe, report_confidence_intervals: true, ..Default::default() }, false);
    oracles.assert_assertion(sch_case_id, "rm_sph_t0_t1_p", rs_rm_sph.pairwise_comparisons[0].raw_p_or_q);
    let mc_rm_sph = rs_rm_sph.tabs.iter().find(|t| t.id == "multiple-comparisons").unwrap();
    let curvebook_doc::ResultCell::ConfidenceInterval {
        lower: curvebook_doc::CiBound::Finite(sph_lo),
        upper: curvebook_doc::CiBound::Finite(sph_hi),
    } = mc_rm_sph.rows[0][6]
    else {
        panic!("expected RM sphericity Scheffe CI");
    };
    oracles.assert_assertion(sch_case_id, "rm_sph_t0_t1_ci_lo", sph_lo);
    oracles.assert_assertion(sch_case_id, "rm_sph_t0_t1_ci_hi", sph_hi);

    // 2. Welch/Brown-Forsythe ANOVA (4 groups) with selected_pairs & control_column.
    let run_welch = |mult: MultiplicitySpec| {
        let spec = AnalysisSpec::new(
            SheetId::new("res-welch-sch"),
            rm_ds.id.clone(),
            AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                method: OneWayMethod::BrownForsytheAndWelch,
                multiplicity: mult,
                ..OneWayAnovaSpec::default()
            }),
        )
        .unwrap();
        run_analysis(&rm_ds, &spec).expect("Welch Scheffe")
    };
    let rs_w_all = run_welch(MultiplicitySpec { method: MultiplicityMethod::Scheffe, report_confidence_intervals: true, ..Default::default() });
    let rs_w_sel = run_welch(MultiplicitySpec { method: MultiplicityMethod::Scheffe, selected_pairs: Some(vec![(0, 1)]), ..Default::default() });
    let rs_w_ctrl = run_welch(MultiplicitySpec { method: MultiplicityMethod::Scheffe, control_column: Some(0), ..Default::default() });
    assert_eq!(rs_w_all.pairwise_comparisons.len(), 6);
    assert_eq!(rs_w_sel.pairwise_comparisons.len(), 1, "Welch Scheffe must honor selected_pairs");
    assert_eq!(rs_w_ctrl.pairwise_comparisons.len(), 3, "Welch Scheffe must honor control_column");
    let pw_all_01 = rs_w_all.pairwise_comparisons.iter().find(|p| p.group_a == 0 && p.group_b == 1).unwrap().raw_p_or_q;
    oracles.assert_assertion(sch_case_id, "welch_t0_t1_p", pw_all_01);
    assert_close(rs_w_sel.pairwise_comparisons[0].raw_p_or_q, pw_all_01, 1e-12, "Welch selected_pairs Scheffe keeps df1 = k - 1");
    let mc_w = rs_w_all.tabs.iter().find(|t| t.id == "multiple-comparisons").unwrap();
    let curvebook_doc::ResultCell::ConfidenceInterval { lower: curvebook_doc::CiBound::Finite(w_lo), upper: curvebook_doc::CiBound::Finite(w_hi) } =
        mc_w.rows[0][6]
    else {
        panic!("expected Welch Scheffe CI");
    };
    oracles.assert_assertion(sch_case_id, "welch_t0_t1_ci_lo", w_lo);
    oracles.assert_assertion(sch_case_id, "welch_t0_t1_ci_hi", w_hi);

    // 3. Factorial ANOVA (2 rows x 3 columns = 6 cells, 4 replicates per cell).
    let mut gt = GroupedTable::new(SubcolumnMode::RawReplicates(4), 3, 2).unwrap();
    gt.row_titles = vec!["R1".into(), "R2".into()];
    for c in 0..3 {
        gt.data_sets[c].title = format!("C{}", c + 1);
    }
    let vals_2x3: [[[f64; 4]; 3]; 2] = [
        [[10.0, 10.6, 9.8, 10.4], [12.0, 12.8, 11.7, 12.3], [15.1, 15.9, 14.8, 15.4]],
        [[11.0, 11.5, 10.7, 11.2], [13.4, 14.0, 13.1, 13.7], [17.2, 18.0, 16.9, 17.5]],
    ];
    for r in 0..2 {
        for c in 0..3 {
            for s in 0..4 {
                gt.data_sets[c].cells[r][s] = Cell::number(vals_2x3[r][c][s]);
            }
        }
    }
    let fac_ds = DataSheet::new(SheetId::new("grp-fac-sch"), "Factorial Scheffe", TableArchetype::Grouped(gt)).unwrap();
    let run_fac = |mode: FactorialComparisonFamilyMode, pre: Vec<(usize, usize)>, mult: MultiplicitySpec| {
        let spec = AnalysisSpec::new(
            SheetId::new("res-fac-sch"),
            fac_ds.id.clone(),
            AnalysisKind::FactorialAnova(FactorialAnovaSpec {
                comparison_family_mode: mode,
                preselected_pairs: pre,
                multiplicity: mult,
                ..FactorialAnovaSpec::default()
            }),
        )
        .unwrap();
        run_analysis(&fac_ds, &spec).expect("Factorial Scheffe")
    };

    // (a) PreselectedPairs with single pair (0, 1) must use df1 = total_cells - 1 = 5 (NOT 1).
    let rs_pre = run_fac(
        FactorialComparisonFamilyMode::PreselectedPairs,
        vec![(0, 1)],
        MultiplicitySpec { method: MultiplicityMethod::Scheffe, ..Default::default() },
    );
    assert_eq!(rs_pre.pairwise_comparisons.len(), 1);
    let rs_pre_lsd = run_fac(
        FactorialComparisonFamilyMode::PreselectedPairs,
        vec![(0, 1)],
        MultiplicitySpec { method: MultiplicityMethod::FisherLsd, ..Default::default() },
    );
    let p_pre_sch = rs_pre.pairwise_comparisons[0].raw_p_or_q;
    let p_pre_lsd = rs_pre_lsd.pairwise_comparisons[0].raw_p_or_q;
    assert!(
        p_pre_sch > p_pre_lsd,
        "PreselectedPairs single-pair Scheffe ({p_pre_sch}) must strictly exceed Fisher LSD ({p_pre_lsd}) because df1 = total_cells - 1 = 5"
    );

    // (b) TwoFactorFamilies vs PerSliceFamilies: TwoFactorFamilies honors (n_slices = 2, k_var = 3)
    //     with Sidak across n_slices = 2 slices (1 - (1 - p_slice)^2), strictly more conservative than PerSliceFamilies.
    let rs_two = run_fac(
        FactorialComparisonFamilyMode::TwoFactorFamilies,
        Vec::new(),
        MultiplicitySpec { method: MultiplicityMethod::Scheffe, ..Default::default() },
    );
    let rs_slice = run_fac(
        FactorialComparisonFamilyMode::PerSliceFamilies,
        Vec::new(),
        MultiplicitySpec { method: MultiplicityMethod::Scheffe, ..Default::default() },
    );
    let p_two_0 = rs_two.pairwise_comparisons[0].raw_p_or_q;
    let p_slice_0 = rs_slice.pairwise_comparisons[0].raw_p_or_q;
    let expected_sidak_two = 1.0 - (1.0 - p_slice_0).powi(2);
    assert_close(p_two_0, expected_sidak_two, 1e-12, "TwoFactorFamilies Scheffe Sidak across n_slices=2");

    // (c) Verify exact df1 = 5 on PreselectedPairs directly against independent R `stats::aov` + `stats::pf`
    oracles.assert_assertion(sch_case_id, "factorial_preselected_p", p_pre_sch);
}

#[test]
fn regression_competing_risks_codes_autopick_source_tags_and_accounting() {
    // N7-1: SurvivalTable with inverted (event_code = 0, censored_code = 1) + competing code 2
    // must match standard (event_code = 1, censored_code = 0) CIFs identically.
    let times = [1., 2., 2., 3., 4., 5., 6., 8.];
    let std_codes = [1., 1., 2., 0., 1., 2., 1., 0.];
    let inv_codes = [0., 0., 2., 1., 0., 2., 0., 1.];

    let mut st_std = SurvivalTable::new(2, 8).unwrap();
    let mut st_inv = SurvivalTable::new(2, 8).unwrap();
    st_inv.event_code = 0;
    st_inv.censored_code = 1;
    for r in 0..8 {
        st_std.times[r] = Cell::number(times[r]);
        st_std.cohorts[0].cells[r][0] = Cell::number(std_codes[r]);
        st_std.cohorts[1].cells[r][0] = Cell::number(std_codes[r]);
        st_inv.times[r] = Cell::number(times[r]);
        st_inv.cohorts[0].cells[r][0] = Cell::number(inv_codes[r]);
        st_inv.cohorts[1].cells[r][0] = Cell::number(inv_codes[r]);
    }
    // Add an excluded status cell in cohort 1 to verify SM-12 symmetric omission & accounting.
    st_std.cohorts[1].cells[7][0].excluded = true;
    st_inv.cohorts[1].cells[7][0].excluded = true;

    let ds_std = DataSheet::new(SheetId::new("cr-std"), "CR Std", TableArchetype::Survival(st_std)).unwrap();
    let ds_inv = DataSheet::new(SheetId::new("cr-inv"), "CR Inv", TableArchetype::Survival(st_inv)).unwrap();
    let sp_std = AnalysisSpec::new(SheetId::new("r-cr-std"), ds_std.id.clone(), AnalysisKind::CompetingRisks(CompetingRisksSpec::default())).unwrap();
    let sp_inv = AnalysisSpec::new(SheetId::new("r-cr-inv"), ds_inv.id.clone(), AnalysisKind::CompetingRisks(CompetingRisksSpec::default())).unwrap();
    let rs_std = run_analysis(&ds_std, &sp_std).unwrap();
    let rs_inv = run_analysis(&ds_inv, &sp_inv).unwrap();
    assert_close(
        rs_inv.lookup_scalar("Final CIF (primary)", Some(0)).unwrap(),
        rs_std.lookup_scalar("Final CIF (primary)", Some(0)).unwrap(),
        1e-12,
        "N7-1 inverted SurvivalTable primary CIF matches standard",
    );
    assert_close(
        rs_inv.lookup_scalar("Final CIF (competing)", Some(0)).unwrap(),
        rs_std.lookup_scalar("Final CIF (competing)", Some(0)).unwrap(),
        1e-12,
        "N7-1 inverted SurvivalTable competing CIF matches standard",
    );
    let acc = rs_inv.observation_accounting.expect("SM-12 competing risks must populate observation_accounting");
    assert_eq!(acc.analyzed, 15);
    assert_eq!(acc.omitted_excluded, 1);
    assert_eq!(acc.excluded_cells, 1);

    // SM-12: selected_data_sets rejects duplicates & OOB, and tags scalars/curves by source cohort index c_idx.
    let mut sp_dup = sp_std.clone();
    sp_dup.selected_data_sets = vec![0, 0];
    assert!(matches!(run_analysis(&ds_std, &sp_dup), Err(StatsError::InvalidParameter { name: "selected_data_sets", .. })));
    let mut sp_oob = sp_std.clone();
    sp_oob.selected_data_sets = vec![5];
    assert!(matches!(run_analysis(&ds_std, &sp_oob), Err(StatsError::MissingColumn { index: 5 })));
    let mut sp_sub = sp_std;
    sp_sub.selected_data_sets = vec![1];
    let rs_sub = run_analysis(&ds_std, &sp_sub).unwrap();
    assert!(rs_sub.lookup_scalar("Final CIF (primary)", Some(1)).is_some());
    assert!(rs_sub.lookup_scalar("Final CIF (primary)", Some(0)).is_none());
    assert_eq!(rs_sub.fitted_curves[0].data_set_index, 1);

    // N7-2 & SM-12 (-0.0 group normalization): MV table with numeric-coded Categorical col 0
    // (including -0.0 and +0.0) must NOT steal col 0 as time/status and must merge -0.0/+0.0 into "0".
    let mut mv = MultipleVariablesTable::new(3, 8).unwrap();
    mv.variables[0].title = String::from("ArmCode");
    mv.variables[0].lock_role(VariableRole::Categorical);
    mv.variables[1].title = String::from("FollowUpTime");
    mv.variables[2].title = String::from("EventStatus");
    let grp_vals = [-0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
    let mv_times = [2.0, 4.0, 6.0, 8.0, 3.0, 5.0, 7.0, 9.0];
    let mv_stats = [1.0, 2.0, 1.0, 0.0, 2.0, 1.0, 2.0, 0.0];
    for r in 0..8 {
        mv.variables[0].cells[r] = Cell::number(grp_vals[r]);
        mv.variables[1].cells[r] = Cell::number(mv_times[r]);
        mv.variables[2].cells[r] = Cell::number(mv_stats[r]);
    }
    let ds_mv = DataSheet::new(SheetId::new("cr-mv-numcat"), "CR MV NumCat", TableArchetype::MultipleVariables(mv)).unwrap();
    let sp_mv = AnalysisSpec::new(SheetId::new("r-cr-mv"), ds_mv.id.clone(), AnalysisKind::CompetingRisks(CompetingRisksSpec::default())).unwrap();
    let rs_mv = run_analysis(&ds_mv, &sp_mv).unwrap();
    assert_close(rs_mv.lookup_scalar("Groups", None).unwrap(), 2.0, 1e-12, "N7-2/SM-12 2 groups (-0.0 merged into 0)");
    assert_close(rs_mv.lookup_scalar("Total subjects", None).unwrap(), 8.0, 1e-12, "N7-2 all 8 subjects retained");
    assert!(rs_mv.tabs.iter().any(|t| t.id == "cr-gray-test"));
}

#[test]
fn w1b_manova_ancova_cmh_scaling_accounting_and_edge_regressions() {
    use curvebook_doc::{AncovaSpec, ObservationAccountingKind, SumOfSquaresType};
    use curvebook_stats::anova::{AncovaObservations, fit_general_ancova};

    // 1. N5-1: MANOVA symmetric D = diag(1/sqrt(E_ii)) scaling makes mixed-unit responses match R 4.5.2 identically.
    let groups: Vec<String> = ["A", "A", "A", "A", "A", "B", "B", "B", "B", "B", "C", "C", "C", "C", "C"].into_iter().map(String::from).collect();
    let y1 = [5.1, 4.9, 4.7, 5.4, 5.0, 6.4, 6.9, 6.5, 6.2, 6.8, 7.1, 7.6, 7.3, 6.9, 7.4];
    let y2 = [3.5, 3.0, 3.2, 3.9, 3.6, 3.2, 3.1, 2.8, 2.9, 3.0, 3.0, 3.4, 2.9, 3.1, 3.2];
    let y3 = [1.4, 1.4, 1.3, 1.7, 1.5, 4.5, 4.9, 4.6, 4.3, 4.8, 5.9, 6.6, 6.3, 5.1, 6.1];
    let obs_scaled: Vec<Vec<f64>> = (0..15).map(|i| vec![y1[i] * 1e5, y2[i] * 1e-9, y3[i]]).collect();
    let names = vec![String::from("Y1_big"), String::from("Y2_tiny"), String::from("Y3")];
    let oracles = load_manova_cmh_cif_oracles();
    let res_sc = one_way_manova(&groups, &obs_scaled, &names, None).expect("mixed-unit MANOVA must succeed");
    oracles.assert_assertion("manova_3group_3response", "pillai_stat", res_sc.pillai.statistic);
    oracles.assert_assertion("manova_3group_3response", "wilks_stat", res_sc.wilks.statistic);
    oracles.assert_assertion("manova_3group_3response", "hl_stat", res_sc.hotelling_lawley.statistic);
    oracles.assert_assertion("manova_3group_3response", "roy_stat", res_sc.roy.statistic);

    // 2. SM-13 & SM-18: MANOVA original column scalar tags, -0.0 group normalization, excluded group-only row accounting,
    //    and Hotelling-Lawley n <= 0 guard (df_e == p + 1 with s == 2 vs exact s == 1).
    let mut mv = MultipleVariablesTable::new(5, 8).unwrap();
    mv.variables[0].title = String::from("Unused");
    mv.variables[1].title = String::from("Group");
    mv.variables[1].lock_role(VariableRole::Categorical);
    mv.variables[2].title = String::from("Y1");
    mv.variables[3].title = String::from("Skip");
    mv.variables[4].title = String::from("Y2");
    let rows_sm18: [(f64, f64, f64); 6] = [(0.0, 1.0, 2.0), (-0.0, 2.0, 4.5), (1.0, 5.0, 1.0), (1.0, 6.5, 2.0), (2.0, 9.0, 7.0), (2.0, 10.2, 8.1)];
    for (r, &(g, a, b)) in rows_sm18.iter().enumerate() {
        mv.variables[1].cells[r] = Cell::number(g);
        mv.variables[2].cells[r] = Cell::number(a);
        mv.variables[4].cells[r] = Cell::number(b);
    }
    // Row 6: excluded group-only row (must count as omitted_excluded in observation_accounting!)
    let mut excl_g = Cell::number(1.0);
    excl_g.excluded = true;
    mv.variables[1].cells[6] = excl_g;
    // Row 7: non-numeric response text cell
    mv.variables[1].cells[7] = Cell::number(0.0);
    mv.variables[2].cells[7] = Cell::text("NA");
    mv.variables[4].cells[7] = Cell::number(3.0);

    let ds_sm = DataSheet::new(SheetId::new("mv-sm13"), "MANOVA SM13", TableArchetype::MultipleVariables(mv)).unwrap();
    let spec_sm = AnalysisSpec::new(
        SheetId::new("res-sm13"),
        ds_sm.id.clone(),
        AnalysisKind::Manova(ManovaSpec { group_column: Some(1), response_columns: vec![2, 4] }),
    )
    .unwrap();
    let rs_sm = run_analysis(&ds_sm, &spec_sm).expect("MANOVA SM13/SM18 succeeds");
    // -0.0 and +0.0 merged into single group "0" -> 3 groups (not 4), df_e = 6 - 3 = 3 == p + 1 => n = 0, s = 2!
    assert_close(rs_sm.scalars.iter().find(|s| s.key == "Groups").unwrap().value, 3.0, 1e-12, "SM-13 -0.0 merged");
    assert!(
        rs_sm.scalars.iter().all(|s| s.key != "Hotelling-Lawley F" && s.key != "Hotelling-Lawley den df" && s.key != "Hotelling-Lawley P"),
        "SM-18 HL n == 0 with s == 2 must omit undefined F/den_df/P"
    );
    // Univariate scalars tagged with original column indices 2 and 4 (NOT dense 0 and 1)!
    let uni_cols: Vec<Option<usize>> = rs_sm.scalars.iter().filter(|s| s.key == "Univariate F").map(|s| s.data_set_index).collect();
    assert_eq!(uni_cols, vec![Some(2), Some(4)]);
    let acc = rs_sm.observation_accounting.as_ref().expect("MANOVA observation_accounting populated");
    assert_eq!(acc.kind, ObservationAccountingKind::ListwiseAnova);
    assert_eq!(acc.analyzed, 6);
    assert_eq!(acc.omitted_excluded, 1);
    assert_eq!(acc.omitted_non_numeric, 1);
    assert_eq!(acc.ignored_non_numeric_cells, 1);

    // 3. MSC-5 & MSC-11: ANCOVA covariate scale invariance (1e-6 and 1e5) + blank trailing rows not omitted.
    let base_rows = vec![
        (0, vec![1.0], 10.2),
        (0, vec![2.5], 13.1),
        (0, vec![4.0], 16.5),
        (0, vec![5.5], 19.0),
        (0, vec![7.0], 22.4),
        (1, vec![1.5], 14.8),
        (1, vec![3.0], 17.5),
        (1, vec![5.0], 22.1),
        (1, vec![6.5], 24.9),
        (2, vec![2.0], 19.2),
        (2, vec![3.5], 22.8),
        (2, vec![4.5], 24.6),
        (2, vec![6.0], 28.0),
        (2, vec![8.0], 31.9),
    ];
    for scale in [1e-6_f64, 1e5_f64] {
        let obs_s = AncovaObservations {
            response_name: "Y".into(),
            group_name: "Group".into(),
            group_levels: vec!["Ctrl".into(), "Low".into(), "High".into()],
            covariate_names: vec!["X".into()],
            rows: base_rows.iter().map(|(g, xv, y)| (*g, vec![xv[0] * scale], *y)).collect(),
            omitted_rows: 0,
        };
        let r = fit_general_ancova(&obs_s, SumOfSquaresType::TypeIII, true, &MultiplicitySpec::default(), ConfidenceLevel::DEFAULT_95)
            .expect("scaled ANCOVA must succeed");
        let hom = r.homogeneity_of_slopes.as_ref().expect("MSC-5 scaled homogeneity test");
        oracles.assert_case(
            "ancova_covariate_scale_invariance_1cov",
            &[
                ("group_f", r.group_term.f_statistic.into()),
                ("emm_ctrl", r.adjusted_means[0].adjusted_mean.into()),
                ("slope", (r.covariate_slopes[0].estimate * scale).into()),
                ("slope_se", (r.covariate_slopes[0].se * scale).into()),
                ("homogeneity_f", hom.f_statistic.into()),
            ],
        );
    }
    // MV ANCOVA with 5 blank trailing rows -> 0 omitted rows & structured observation_accounting populated.
    let mut mv_anc = MultipleVariablesTable::new(3, 14).unwrap();
    mv_anc.variables[0].title = "Y".into();
    mv_anc.variables[1].title = "G".into();
    mv_anc.variables[1].lock_role(VariableRole::Categorical);
    mv_anc.variables[2].title = "X".into();
    for (r, (y, g, x)) in [
        (10.0, "A", 1.0),
        (12.2, "A", 2.0),
        (14.1, "A", 3.0),
        (14.0, "B", 1.0),
        (16.1, "B", 2.0),
        (18.0, "B", 3.0),
        (20.0, "C", 1.0),
        (22.2, "C", 2.0),
        (24.1, "C", 3.0),
    ]
    .into_iter()
    .enumerate()
    {
        mv_anc.variables[0].cells[r] = Cell::number(y);
        mv_anc.variables[1].cells[r] = Cell::text(g);
        mv_anc.variables[2].cells[r] = Cell::number(x);
    }
    let ds_anc = DataSheet::new(SheetId::new("mv-anc-blank"), "ANCOVA Blank", TableArchetype::MultipleVariables(mv_anc)).unwrap();
    let spec_anc = AnalysisSpec::new(
        SheetId::new("res-anc-blank"),
        ds_anc.id.clone(),
        AnalysisKind::Ancova(AncovaSpec { response_column: 0, group_column: 1, covariate_columns: vec![2], ..AncovaSpec::default() }),
    )
    .unwrap();
    let rs_anc = run_analysis(&ds_anc, &spec_anc).expect("ANCOVA with trailing blanks succeeds");
    let anc_acc = rs_anc.observation_accounting.as_ref().expect("ANCOVA observation_accounting populated");
    assert_eq!(anc_acc.analyzed, 9);
    assert_eq!(anc_acc.rows_omitted(), 0, "MSC-11 blank trailing rows must not count as omitted");

    // 4. MSC-8, N5-2, N5-3, MSC-11: CMH Citardauq stability near psi=1+2e-12, strict MV column/count picking,
    //    and row-unit observation_accounting.
    // Near psi = 1 + 2e-12 with large counts (a*d / (b*c) very slightly above 1)
    let near1_strata = vec![
        CmhStratum { label: "S1".into(), a: 500_000_001, b: 500_000_000, c: 500_000_000, d: 500_000_001 },
        CmhStratum { label: "S2".into(), a: 500_000_000, b: 500_000_000, c: 500_000_000, d: 500_000_000 },
    ];
    let r_near1 = cochran_mantel_haenszel(&near1_strata, ConfidenceLevel::DEFAULT_95).expect("near-1 large CMH succeeds");
    let a_hat0 = r_near1.strata[0].fitted_a_mh.expect("MSC-8 fitted_a_mh must not fail near psi=1");
    let b_hat0 = 1_000_000_001.0 - a_hat0;
    let c_hat0 = 1_000_000_001.0 - a_hat0;
    let d_hat0 = 2_000_000_002.0 - 2_000_000_002.0 + a_hat0;
    let psi_check = (a_hat0 * d_hat0) / (b_hat0 * c_hat0);
    assert_close(psi_check, r_near1.common_or.unwrap(), 1e-11, "MSC-8 Citardauq fitted a satisfies OR = psi");

    // N5-2: MV CMH with 3 categorical cols + numeric "Age" column (integers!) must NOT treat "Age" as frequency weight!
    let mut mv_age = MultipleVariablesTable::new(4, 10).unwrap();
    mv_age.variables[0].title = "Exposure".into();
    mv_age.variables[0].lock_role(VariableRole::Categorical);
    mv_age.variables[1].title = "Outcome".into();
    mv_age.variables[1].lock_role(VariableRole::Categorical);
    mv_age.variables[2].title = "Stratum".into();
    mv_age.variables[2].lock_role(VariableRole::Categorical);
    mv_age.variables[3].title = "Age".into();
    let age_rows = [
        ("E", "Y", "S1", 45.0),
        ("E", "N", "S1", 52.0),
        ("U", "Y", "S1", 61.0),
        ("U", "N", "S1", 39.0),
        ("E", "Y", "S2", 48.0),
        ("E", "Y", "S2", 55.0),
        ("E", "N", "S2", 42.0),
        ("U", "Y", "S2", 50.0),
        ("U", "N", "S2", 37.0),
        ("U", "N", "S2", 64.0),
    ];
    for (r, &(e, o, s, age)) in age_rows.iter().enumerate() {
        mv_age.variables[0].cells[r] = Cell::text(e);
        mv_age.variables[1].cells[r] = Cell::text(o);
        mv_age.variables[2].cells[r] = Cell::text(s);
        mv_age.variables[3].cells[r] = Cell::number(age);
    }
    let ds_age = DataSheet::new(SheetId::new("mv-cmh-age"), "CMH Age", TableArchetype::MultipleVariables(mv_age)).unwrap();
    let spec_age =
        AnalysisSpec::new(SheetId::new("res-cmh-age"), ds_age.id.clone(), AnalysisKind::CochranMantelHaenszel(CmhSpec::default())).unwrap();
    let rs_age = run_analysis(&ds_age, &spec_age).expect("CMH with Age column succeeds");
    assert_close(
        rs_age.scalars.iter().find(|s| s.key == "Total N").unwrap().value,
        10.0,
        1e-12,
        "N5-2 Age column must not be silently used as count weights",
    );
    assert!(rs_age.tabs[0].footnotes.iter().any(|f| f.contains("1 observation per row")));
    let cmh_acc = rs_age.observation_accounting.as_ref().expect("N5-3/MSC-11 CMH observation_accounting populated");
    assert_eq!(cmh_acc.analyzed, 10);

    // N5-2: MV CMH with only 2 categorical columns + 1 numeric column must reject (no numeric-as-stratum fallback).
    let mut mv_2cat = MultipleVariablesTable::new(3, 4).unwrap();
    mv_2cat.variables[0].lock_role(VariableRole::Categorical);
    mv_2cat.variables[1].lock_role(VariableRole::Categorical);
    for (r, &(e, o, x)) in [("E", "Y", 1.0), ("E", "N", 1.0), ("U", "Y", 2.0), ("U", "N", 2.0)].iter().enumerate() {
        mv_2cat.variables[0].cells[r] = Cell::text(e);
        mv_2cat.variables[1].cells[r] = Cell::text(o);
        mv_2cat.variables[2].cells[r] = Cell::number(x);
    }
    let ds_2cat = DataSheet::new(SheetId::new("mv-cmh-2cat"), "CMH 2Cat", TableArchetype::MultipleVariables(mv_2cat)).unwrap();
    let spec_2cat =
        AnalysisSpec::new(SheetId::new("res-cmh-2cat"), ds_2cat.id.clone(), AnalysisKind::CochranMantelHaenszel(CmhSpec::default())).unwrap();
    assert!(matches!(run_analysis(&ds_2cat, &spec_2cat), Err(StatsError::IncompatibleAnalysisSpec { .. })));
}

#[test]
fn regression_competing_risks_preserves_explicit_spec_and_discloses_fallback() {
    // T1A-1 Scenario A: SurvivalTable has censored=0, event=2, while the user explicitly
    // specifies {censored=0, primary=1, competing=Some(2)}. Must NOT override user primary=1
    // with table event=2 (which previously caused InvalidParameter primary == competing).
    let mut st_explicit = SurvivalTable::new(2, 6).unwrap();
    st_explicit.censored_code = 0;
    st_explicit.event_code = 2;
    let c0_t = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
    let c0_s = [1.0, 2.0, 0.0, 1.0, 2.0, 0.0];
    let c1_t = [2.0, 3.0, 4.0, 5.0, 6.0, 7.0];
    let c1_s = [2.0, 1.0, 0.0, 2.0, 0.0, 1.0];
    for r in 0..6 {
        st_explicit.times[r] = Cell::number(c0_t[r]);
        st_explicit.cohorts[0].cells[r][0] = Cell::number(c0_s[r]);
        st_explicit.cohorts[1].cells[r][0] = Cell::number(c1_s[r]);
    }
    let _ = c1_t; // shared time column on SurvivalTable
    let ds_explicit = DataSheet::new(SheetId::new("cr-t1a1-exp"), "CR Explicit", TableArchetype::Survival(st_explicit.clone())).unwrap();
    let mut st_ref = st_explicit;
    st_ref.censored_code = 0;
    st_ref.event_code = 1;
    let ds_ref = DataSheet::new(SheetId::new("cr-t1a1-ref"), "CR Ref", TableArchetype::Survival(st_ref)).unwrap();

    let sp_explicit = AnalysisSpec::new(
        SheetId::new("r-cr-exp"),
        ds_explicit.id.clone(),
        AnalysisKind::CompetingRisks(CompetingRisksSpec {
            censored_code: 0.0,
            primary_event_code: 1.0,
            competing_event_code: Some(2.0),
            ..CompetingRisksSpec::default()
        }),
    )
    .unwrap();
    let sp_ref = AnalysisSpec::new(
        SheetId::new("r-cr-ref"),
        ds_ref.id.clone(),
        AnalysisKind::CompetingRisks(CompetingRisksSpec {
            censored_code: 0.0,
            primary_event_code: 1.0,
            competing_event_code: Some(2.0),
            ..CompetingRisksSpec::default()
        }),
    )
    .unwrap();

    let rs_explicit = run_analysis(&ds_explicit, &sp_explicit).expect("T1A-1 explicit CR spec must not be overridden into InvalidParameter");
    let rs_ref = run_analysis(&ds_ref, &sp_ref).unwrap();
    // Exact Aalen-Johansen hand/reference check on c0 [1(p),2(c),3(0),4(p),5(c),6(0)]:
    // S=[1, 5/6, 2/3, 2/3, 4/9, 4/9]; dCIF_p(1)=1/6, dCIF_p(4)=(2/3)*(1/3)=2/9 => 7/18.
    assert_close(rs_explicit.lookup_scalar("Final CIF (primary)", Some(0)).unwrap(), 7.0 / 18.0, 1e-12, "explicit primary=1 CIF");
    assert_close(
        rs_explicit.lookup_scalar("Final CIF (primary)", Some(0)).unwrap(),
        rs_ref.lookup_scalar("Final CIF (primary)", Some(0)).unwrap(),
        1e-12,
        "explicit CR matches SurvivalTable(event=1)",
    );
    assert!(!rs_explicit.checklist.iter().any(|c| c.assumption.contains("fallback")), "explicit CR spec must not emit fallback checklist warning");

    // T1A-1 Scenario B: Table uses censored=1, event=2, and user leaves CompetingRisksSpec at
    // defaults (0, 1, None). Fallback must adopt table's codes AND disclose them explicitly.
    let mut st_fb = SurvivalTable::new(2, 5).unwrap();
    st_fb.censored_code = 1;
    st_fb.event_code = 2;
    let fb_s0 = [2.0, 3.0, 1.0, 2.0, 1.0]; // 2 primary (code 2), 1 competing (code 3), 2 censored (code 1)
    let fb_s1 = [3.0, 2.0, 1.0, 3.0, 2.0]; // 2 primary (code 2), 2 competing (code 3), 1 censored (code 1)
    for r in 0..5 {
        st_fb.times[r] = Cell::number((r + 1) as f64);
        st_fb.cohorts[0].cells[r][0] = Cell::number(fb_s0[r]);
        st_fb.cohorts[1].cells[r][0] = Cell::number(fb_s1[r]);
    }
    let ds_fb = DataSheet::new(SheetId::new("cr-t1a1-fb"), "CR Fallback", TableArchetype::Survival(st_fb)).unwrap();
    let sp_fb = AnalysisSpec::new(SheetId::new("r-cr-fb"), ds_fb.id.clone(), AnalysisKind::CompetingRisks(CompetingRisksSpec::default())).unwrap();
    let rs_fb = run_analysis(&ds_fb, &sp_fb).unwrap();
    let sum_tab = rs_fb.tabs.iter().find(|t| t.id == "cr-summary").unwrap();
    let num_at =
        |col: usize| sum_tab.rows[0][col].as_f64().unwrap_or_else(|| panic!("expected numeric cell at col {col}, got {:?}", sum_tab.rows[0][col]));
    // Cohort 0 must count primary=2 (code 2.0), NOT primary=2 from censored=1.0!
    assert_close(num_at(1), 2.0, 1e-12, "cohort 0 adopted primary=2 count");
    assert_close(num_at(2), 1.0, 1e-12, "cohort 0 adopted competing=3 count");
    assert_close(num_at(3), 2.0, 1e-12, "cohort 0 adopted censored=1 count");
    assert!(
        sum_tab.footnotes.iter().any(|f| f.contains("censored = 1") && f.contains("primary event = 2")),
        "fallback footnote must disclose adopted codes, got {:?}",
        sum_tab.footnotes
    );
    assert!(
        rs_fb.checklist.iter().any(|c| {
            c.status == curvebook_doc::ChecklistStatus::Warn
                && c.assumption == "Competing-risks status code fallback"
                && c.explanation.contains("censored = 1")
                && c.explanation.contains("primary event = 2")
                && c.diagnostic_metric.as_deref().is_some_and(|m| m.contains("censored = 1") && m.contains("primary = 2"))
        }),
        "fallback checklist must warn with adopted codes, got {:?}",
        rs_fb.checklist
    );
}

/// Gray (1988, Section 4, Table 1): empirical size of the nominal 5% test under the paper's own
/// null design, rerun with a fixed seed. Each simulated data set is tested at rho = 1, 0 and -1.
#[test]
fn gray_test_size_matches_gray_1988_table1_simulation_design() {
    let oracles =
        CaseFile::from_json_str("crates/stats/tests/oracles/gray_1988_simulation.json", include_str!("../oracles/gray_1988_simulation.json"))
            .expect("valid gray_1988_simulation.json");
    let case_id = "gray_1988_table1_null_sizes";
    let case = oracles.case(case_id).unwrap();
    let n = usize::try_from(case.input_i64(&oracles.file, "n_per_group").unwrap()).unwrap();
    let reps = usize::try_from(case.input_i64(&oracles.file, "replications").unwrap()).unwrap();
    let seed = u64::try_from(case.input_i64(&oracles.file, "seed").unwrap()).unwrap();
    let group_counts = case.input_f64_vec(&oracles.file, "groups").unwrap();
    let censoring_percent = case.input_f64_vec(&oracles.file, "censoring_percent").unwrap();
    let censoring_upper = case.input_f64_vec(&oracles.file, "censoring_uniform_upper").unwrap();
    let rhos = case.input_f64_vec(&oracles.file, "rho").unwrap();
    // Every rate must also sit near the nominal 5%: 3.5 Monte Carlo standard errors of `reps` samples.
    let nominal_band = 3.5 * (0.05 * 0.95 / reps as f64).sqrt();
    let mut rng = DeterministicRng::from_seed(seed);
    for (&cens_pct, &upper) in censoring_percent.iter().zip(&censoring_upper) {
        for &k in &group_counts {
            let k = k as usize;
            let mut rejections = vec![0usize; rhos.len()];
            for _ in 0..reps {
                let groups: Vec<(String, Vec<CompetingRiskObservation>)> = (0..k)
                    .map(|g| {
                        let obs = (0..n)
                            .map(|_| {
                                let cause =
                                    if rng.next_f64() < 0.5 { CompetingRiskStatus::PrimaryEvent } else { CompetingRiskStatus::CompetingEvent };
                                let failure = -rng.next_open_f64().ln();
                                if upper > 0.0 {
                                    let censor = upper * rng.next_f64();
                                    if censor < failure {
                                        return CompetingRiskObservation { time: censor, status: CompetingRiskStatus::Censored };
                                    }
                                }
                                CompetingRiskObservation { time: failure, status: cause }
                            })
                            .collect();
                        (format!("G{g}"), obs)
                    })
                    .collect();
                for (slot, &rho) in rhos.iter().enumerate() {
                    let res = gray_k_sample_test(&groups, CompetingRiskStatus::PrimaryEvent, rho).unwrap();
                    if res.p_value < 0.05 {
                        rejections[slot] += 1;
                    }
                }
            }
            for (slot, &rho) in rhos.iter().enumerate() {
                let rate = rejections[slot] as f64 / reps as f64;
                assert!(
                    (rate - 0.05).abs() <= nominal_band,
                    "size {rate} for K = {k}, {cens_pct}% censored, rho = {rho} is not within {nominal_band} of 0.05"
                );
                oracles.assert_assertion(case_id, &format!("size_k{k}_cens{cens_pct}_rho{rho}"), rate);
            }
        }
    }
}
