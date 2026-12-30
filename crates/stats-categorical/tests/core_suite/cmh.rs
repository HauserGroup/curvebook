//! Stratified `2 × 2 × K` Cochran–Mantel–Haenszel test, Robins–Breslow–Greenland CI, and
//! Breslow–Day / Tarone homogeneity test (`curvebook_stats_categorical::categorical`).

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, CmhSpec, ContingencyTable, DataSheet, MultipleVariablesTable, SheetId, TableArchetype, VariableRole,
};
use curvebook_math::ConfidenceLevel;
use curvebook_stats_categorical::categorical::{CmhStratum, cochran_mantel_haenszel};
use curvebook_stats_categorical::{StatsError, run_categorical_analysis as run_analysis};
use curvebook_testkit::assert_close;
use curvebook_testkit::oracle::CaseFile;

fn load_manova_cmh_cif_oracles() -> CaseFile {
    CaseFile::from_json_str(
        "crates/stats/tests/oracles/manova_cmh_cif_oracles.json",
        include_str!("../../../stats/tests/oracles/manova_cmh_cif_oracles.json"),
    )
    .expect("valid R 4.6.1 MANOVA/CMH/CIF oracle case file")
}

fn load_manova_cmh_cif_legacy_oracles() -> CaseFile {
    CaseFile::from_json_str("crates/stats/tests/oracles/manova_cmh_cif.json", include_str!("../../../stats/tests/oracles/manova_cmh_cif.json"))
        .expect("valid legacy R 4.5.2 MANOVA/CMH/CIF oracle case file")
}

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
fn cmh_citardauq_mv_column_selection_and_accounting_regressions() {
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

    // MV CMH with 3 categorical cols + numeric "Age" column (integers!) must NOT treat "Age" as frequency weight.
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

    // MV CMH with only 2 categorical columns + 1 numeric column must reject (no numeric-as-stratum fallback).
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
fn f59d_cmh_mv_honors_pinned_exposure_and_outcome_polarity_and_rejects_missing_levels() {
    use curvebook_doc::{LevelNumbering, LevelOrderKind, LevelOrderSpec};

    // Build a 2-stratum MV CMH table with distinct OR != 1 so polarity flips invert OR -> 1/OR.
    let rows: &[(&str, &str, &str, f64)] = &[
        ("Exposed", "Event", "S1", 20.0),
        ("Exposed", "NoEvent", "S1", 5.0),
        ("Unexposed", "Event", "S1", 6.0),
        ("Unexposed", "NoEvent", "S1", 18.0),
        ("Exposed", "Event", "S2", 15.0),
        ("Exposed", "NoEvent", "S2", 4.0),
        ("Unexposed", "Event", "S2", 5.0),
        ("Unexposed", "NoEvent", "S2", 16.0),
    ];
    let mut mv = MultipleVariablesTable::new(4, rows.len()).unwrap();
    mv.variables[0].title = String::from("Exposure");
    mv.variables[0].lock_role(VariableRole::Categorical);
    mv.variables[1].title = String::from("Outcome");
    mv.variables[1].lock_role(VariableRole::Categorical);
    mv.variables[2].title = String::from("Stratum");
    mv.variables[2].lock_role(VariableRole::Categorical);
    mv.variables[3].title = String::from("Count");
    for (r, &(e, o, s, c)) in rows.iter().enumerate() {
        mv.variables[0].cells[r] = Cell::text(e);
        mv.variables[1].cells[r] = Cell::text(o);
        mv.variables[2].cells[r] = Cell::text(s);
        mv.variables[3].cells[r] = Cell::number(c);
    }
    let cmh_spec =
        CmhSpec { exposure_column: Some(0), outcome_column: Some(1), stratum_column: Some(2), count_column: Some(3), continuity_correction: true };
    let ds_base = DataSheet::new(SheetId::new("mv-cmh-pin"), "CMH Pin", TableArchetype::MultipleVariables(mv.clone())).unwrap();
    let mut spec = AnalysisSpec::new(SheetId::new("res-cmh-pin"), ds_base.id.clone(), AnalysisKind::CochranMantelHaenszel(cmh_spec)).unwrap();
    spec.level_numbering = vec![
        LevelNumbering::single(0, vec![String::from("Exposed"), String::from("Unexposed")]),
        LevelNumbering::single(1, vec![String::from("Event"), String::from("NoEvent")]),
    ];
    let base_res = run_analysis(&ds_base, &spec).expect("baseline CMH");
    let base_or = base_res.lookup_scalar("Common OR (Mantel-Haenszel)", None).expect("base OR");
    assert!(base_or > 5.0, "expected OR > 5, got {base_or}");

    // Reverse Exposure's column level_order; pinned level_numbering must keep the EXACT same OR!
    let mut mv_reord = mv.clone();
    mv_reord.variables[0].level_order = LevelOrderSpec { order: LevelOrderKind::Alphabetical, reversed: true };
    let ds_reord = DataSheet::new(SheetId::new("mv-cmh-pin"), "CMH Pin", TableArchetype::MultipleVariables(mv_reord)).unwrap();
    let reord_res = run_analysis(&ds_reord, &spec).expect("reordered CMH with pinning");
    let reord_or = reord_res.lookup_scalar("Common OR (Mantel-Haenszel)", None).expect("reord OR");
    assert!((reord_or - base_or).abs() < 1e-12, "pinned CMH OR must stay {base_or}, got {reord_or}");

    // Excluding all `Exposed` rows fails with `InvalidParameter { name: "exposure_level", value: 0.0 }`.
    let mut mv_no_exp = mv.clone();
    for (r, &(e, _, _, _)) in rows.iter().enumerate() {
        if e == "Exposed" {
            mv_no_exp.variables[0].cells[r].excluded = true;
        }
    }
    let ds_no_exp = DataSheet::new(SheetId::new("mv-cmh-pin"), "CMH Pin", TableArchetype::MultipleVariables(mv_no_exp)).unwrap();
    let exp_err = run_analysis(&ds_no_exp, &spec).expect_err("missing pinned exposure level must fail");
    assert!(matches!(exp_err, StatsError::InvalidParameter { name: "exposure_level", value } if value == 0.0), "{exp_err:?}");

    // Excluding all `Event` rows fails with `InvalidParameter { name: "outcome_level", value: 1.0 }`.
    let mut mv_no_out = mv;
    for (r, &(_, o, _, _)) in rows.iter().enumerate() {
        if o == "Event" {
            mv_no_out.variables[1].cells[r].excluded = true;
        }
    }
    let ds_no_out = DataSheet::new(SheetId::new("mv-cmh-pin"), "CMH Pin", TableArchetype::MultipleVariables(mv_no_out)).unwrap();
    let out_err = run_analysis(&ds_no_out, &spec).expect_err("missing pinned outcome level must fail");
    assert!(matches!(out_err, StatsError::InvalidParameter { name: "outcome_level", value } if value == 1.0), "{out_err:?}");
}
