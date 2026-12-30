//! `D1` R 4.5.2 numerical oracles and degenerate edge-case tests for one-way MANOVA
//! (Pillai, Wilks, Hotelling–Lawley, Roy, SSCP H/E, univariate ANOVAs).

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, DataSheet, ManovaSpec, MultipleVariablesTable, ObservationAccountingKind, SheetId, TableArchetype, VariableRole,
};
use curvebook_stats_multivariate::StatsError;
use curvebook_stats_multivariate::manova::one_way_manova;
use curvebook_stats_multivariate::run_multivariate_and_manova_analysis as run_analysis;
use curvebook_testkit::oracle::CaseFile;

fn load_manova_cmh_cif_oracles() -> CaseFile {
    CaseFile::from_json_str(
        "crates/stats/tests/oracles/manova_cmh_cif_oracles.json",
        include_str!("../../../stats/tests/oracles/manova_cmh_cif_oracles.json"),
    )
    .expect("valid R 4.6.1 MANOVA/CMH/CIF oracle case file")
}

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
fn manova_scaling_accounting_and_hl_boundary_regressions() {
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
    crate::common::assert_close(rs_sm.scalars.iter().find(|s| s.key == "Groups").unwrap().value, 3.0, 1e-12, "SM-13 -0.0 merged");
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
}

#[test]
fn manova_extreme_scale_invariance_and_perfect_separation_reporting() {
    // 1. Responses scaled by 1e-160 and 1e160 must not falsely return ZeroVariance and
    //    must preserve Pillai, Wilks, Hotelling-Lawley, Roy, and univariate F/P/eta^2.
    let groups: Vec<String> = ["A", "A", "A", "A", "B", "B", "B", "B", "C", "C", "C", "C"].into_iter().map(String::from).collect();
    let base_obs: Vec<Vec<f64>> = vec![
        vec![1.0, 2.0],
        vec![1.2, 2.5],
        vec![0.8, 1.8],
        vec![1.1, 2.1],
        vec![4.0, 5.0],
        vec![4.3, 4.7],
        vec![3.8, 5.3],
        vec![4.1, 4.9],
        vec![7.0, 1.0],
        vec![7.4, 1.3],
        vec![6.7, 0.8],
        vec![7.1, 1.1],
    ];
    let names = vec![String::from("Y1"), String::from("Y2")];
    let base = one_way_manova(&groups, &base_obs, &names, None).unwrap();
    for scale in [1e-160_f64, 1e160_f64] {
        let obs_sc: Vec<Vec<f64>> = base_obs.iter().map(|r| r.iter().map(|&v| v * scale).collect()).collect();
        let sc = one_way_manova(&groups, &obs_sc, &names, None).unwrap_or_else(|e| panic!("scale={scale:e} failed: {e:?}"));
        crate::common::assert_close(sc.pillai.statistic, base.pillai.statistic, 1e-10, "Pillai");
        crate::common::assert_close(sc.wilks.statistic, base.wilks.statistic, 1e-10, "Wilks");
        crate::common::assert_close(sc.hotelling_lawley.statistic, base.hotelling_lawley.statistic, 1e-10, "HL");
        crate::common::assert_close(sc.roy.statistic, base.roy.statistic, 1e-10, "Roy");
        for j in 0..2 {
            crate::common::assert_close(sc.univariate[j].f_statistic, base.univariate[j].f_statistic, 1e-9, "univariate F");
            crate::common::assert_close(sc.univariate[j].eta_squared, base.univariate[j].eta_squared, 1e-10, "univariate eta^2");
        }
    }

    // 2. Extreme separation (approx_f = +Inf, p = 0, den_df > 0) publishes P = 0 and den_df,
    //    renders "∞" for Approx. F, and never falsely claims "insufficient error df".
    let mut mv = MultipleVariablesTable::new(3, 12).unwrap();
    mv.variables[0].title = String::from("Group");
    mv.variables[0].lock_role(VariableRole::Categorical);
    mv.variables[1].title = String::from("Y1");
    mv.variables[2].title = String::from("Y2");
    let sep_rows: [(&str, f64, f64); 12] = [
        ("A", 0.0, 0.0),
        ("A", 1e-12, 0.0),
        ("A", 0.0, 1e-12),
        ("A", -1e-12, 1e-12),
        ("B", 1e6, 0.0),
        ("B", 1e6 + 1e-12, 0.0),
        ("B", 1e6, 1e-12),
        ("B", 1e6 - 1e-12, 1e-12),
        ("C", 0.0, 1e6),
        ("C", 1e-12, 1e6),
        ("C", 0.0, 1e6 + 1e-12),
        ("C", -1e-12, 1e6 + 1e-12),
    ];
    for (r, &(g, a, b)) in sep_rows.iter().enumerate() {
        mv.variables[0].cells[r] = Cell::text(g);
        mv.variables[1].cells[r] = Cell::number(a);
        mv.variables[2].cells[r] = Cell::number(b);
    }
    let ds = DataSheet::new(SheetId::new("mv-sep-manova"), "MANOVA Sep", TableArchetype::MultipleVariables(mv)).unwrap();
    let spec = AnalysisSpec::new(
        SheetId::new("res-sep-manova"),
        ds.id.clone(),
        AnalysisKind::Manova(ManovaSpec { group_column: Some(0), response_columns: vec![1, 2] }),
    )
    .unwrap();
    let rs = run_analysis(&ds, &spec).expect("extreme separation MANOVA must succeed");
    assert!(rs.scalars.iter().any(|s| s.key == "Pillai P" && s.value == 0.0), "Pillai P = 0.0 must be published: {:?}", rs.scalars);
    assert!(rs.scalars.iter().any(|s| s.key == "Pillai den df" && s.value > 0.0), "Pillai den df must be published");
    let mv_tab = rs.tabs.iter().find(|t| t.id == "manova-multivariate").unwrap();
    let pillai_row = &mv_tab.rows[0];
    assert!(
        matches!(&pillai_row[1], curvebook_doc::ResultCell::Text(s) if s == "∞"),
        "expected ∞ cell for Pillai Approx. F, got {:?}",
        pillai_row[1]
    );
    assert!(matches!(&pillai_row[4], curvebook_doc::ResultCell::PValue { raw, .. } if *raw == 0.0), "expected PValue(0.0), got {:?}", pillai_row[4]);
    assert!(
        matches!(&pillai_row[5], curvebook_doc::ResultCell::Text(s) if !s.contains("insufficient error df")),
        "must not claim insufficient error df: {:?}",
        pillai_row[5]
    );
}

#[test]
fn manova_extreme_scale_sheet_marks_squared_overflow_without_dropping_cells() {
    let build_rs = |scale: f64| {
        let mut mv = MultipleVariablesTable::new(3, 10).unwrap();
        mv.variables[0].title = String::from("G");
        mv.variables[0].role = VariableRole::Categorical;
        mv.variables[1].title = String::from("Y1");
        mv.variables[2].title = String::from("Y2");
        let y1 = [2.1, 4.3, 5.8, 8.2, 9.9, 6.2, 8.0, 10.4, 12.1, 14.3];
        let y2 = [5.0, 6.1, 5.5, 7.2, 6.8, 12.1, 13.4, 11.9, 14.2, 13.8];
        for r in 0..10 {
            mv.variables[0].cells[r] = Cell::text(if r < 5 { "A" } else { "B" });
            mv.variables[1].cells[r] = Cell::number(y1[r] * scale);
            mv.variables[2].cells[r] = Cell::number(y2[r] * scale);
        }
        let ds = DataSheet::new(SheetId::new("mv-scale"), "MANOVA Scale", TableArchetype::MultipleVariables(mv)).unwrap();
        let spec = AnalysisSpec::new(
            SheetId::new("res-scale"),
            ds.id.clone(),
            AnalysisKind::Manova(ManovaSpec { group_column: Some(0), response_columns: vec![1, 2] }),
        )
        .unwrap();
        run_analysis(&ds, &spec).unwrap()
    };

    let base = build_rs(1.0);
    let hi = build_rs(1e160);
    let base_p = base.scalars.iter().find(|s| s.key == "Pillai P").unwrap().value;
    let hi_p = hi.scalars.iter().find(|s| s.key == "Pillai P").unwrap().value;
    assert!((hi_p - base_p).abs() <= 1e-10, "1e160 MANOVA Pillai P drifted: base={base_p}, hi={hi_p}");

    let sscp_h = hi.tabs.iter().find(|t| t.id == "manova-sscp-h").expect("manova-sscp-h");
    assert!(
        sscp_h.rows.iter().flatten().all(|c| !matches!(c, curvebook_doc::ResultCell::Empty)),
        "1e160 manova-sscp-h must mark overflow instead of dropping to Empty"
    );
    assert!(sscp_h.rows.iter().flatten().any(|c| matches!(c, curvebook_doc::ResultCell::Text(s) if s == "Exceeds f64 range")));
}
