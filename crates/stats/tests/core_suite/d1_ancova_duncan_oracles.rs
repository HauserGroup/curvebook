//! Base R 4.5.2 D1 integration oracles for General ANCOVA, Duncan multiple-range, and Holm-Bonferroni.
//! Reproduce reference numbers with `crates/stats/tests/reference/d1_ancova_duncan_oracles.R`.

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, AncovaSpec, Cell, ColumnDesignHint, ColumnTable, DataSheet, MultipleVariablesTable, MultiplicityMethod,
    MultiplicitySpec, OneWayAnovaSpec, OneWayMethod, ResultCell, SheetId, SumOfSquaresType, TableArchetype, VariableRole,
};
use curvebook_stats::run_analysis;
use curvebook_testkit::assert_approx_eq;

fn cell_num(cell: &ResultCell) -> f64 {
    match cell {
        ResultCell::Number { value, .. } => *value,
        other => panic!("expected Number cell, got {other:?}"),
    }
}

fn cell_p(cell: &ResultCell) -> f64 {
    match cell {
        ResultCell::PValue { raw, .. } => *raw,
        ResultCell::Number { value, .. } => *value,
        other => panic!("expected PValue cell, got {other:?}"),
    }
}

#[test]
fn d1_oracle_general_ancova_type1_type3_emms_homogeneity_and_pairwise_match_r_4_5_2() {
    // 3 groups (Ctrl n=6, Low n=5, High n=7) x 2 continuous covariates (x1, x2), total n = 18.
    let grp_col =
        ["Ctrl", "Ctrl", "Ctrl", "Ctrl", "Ctrl", "Ctrl", "Low", "Low", "Low", "Low", "Low", "High", "High", "High", "High", "High", "High", "High"];
    let x1_col = [1.2, 2.0, 3.1, 4.0, 5.2, 6.1, 1.5, 2.8, 3.6, 4.9, 6.0, 1.0, 2.2, 3.0, 4.1, 5.0, 5.8, 6.7];
    let x2_col = [10.0, 8.5, 11.2, 9.4, 12.1, 7.8, 9.2, 11.5, 8.0, 10.6, 12.8, 7.5, 10.2, 11.8, 8.9, 9.6, 12.4, 10.1];
    let y_col = [24.1, 24.8, 30.2, 31.0, 37.5, 36.4, 29.6, 35.8, 34.4, 42.1, 47.9, 32.8, 39.2, 43.0, 44.1, 47.8, 53.5, 54.0];

    let mut mv = MultipleVariablesTable::new(4, grp_col.len()).unwrap();
    mv.variables[0].title = String::from("Group");
    mv.variables[0].lock_role(VariableRole::Categorical);
    mv.variables[1].title = String::from("X1");
    mv.variables[2].title = String::from("X2");
    mv.variables[3].title = String::from("Y");
    for r in 0..grp_col.len() {
        mv.variables[0].cells[r] = Cell::text(grp_col[r]);
        mv.variables[1].cells[r] = Cell::number(x1_col[r]);
        mv.variables[2].cells[r] = Cell::number(x2_col[r]);
        mv.variables[3].cells[r] = Cell::number(y_col[r]);
    }
    let sheet = DataSheet::new(SheetId::new("mv-ancova"), "General ANCOVA", TableArchetype::MultipleVariables(mv)).unwrap();

    // 1. Type III ANCOVA + Holm-Bonferroni pairwise EMM comparisons + Homogeneity of Slopes
    let spec_t3 = AnalysisSpec::new(
        SheetId::new("res-anc-t3"),
        sheet.id.clone(),
        AnalysisKind::Ancova(AncovaSpec {
            response_column: 3,
            group_column: 0,
            covariate_columns: vec![1, 2],
            ss_type: SumOfSquaresType::TypeIII,
            test_homogeneity_of_slopes: true,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::HolmBonferroni, threshold: 0.05, ..MultiplicitySpec::default() },
            ..AncovaSpec::default()
        }),
    )
    .unwrap();
    let rs3 = run_analysis(&sheet, &spec_t3).unwrap();

    assert_approx_eq(rs3.lookup_scalar("Residual MS", None).unwrap(), 0.242_407_297_938, 1e-9, 1e-9, "ANCOVA MS_err");
    assert_approx_eq(rs3.lookup_scalar("Residual df", None).unwrap(), 13.0, 1e-12, 0.0, "ANCOVA df_err");
    assert_approx_eq(rs3.lookup_scalar("R squared", None).unwrap(), 0.997_691_832_538, 1e-9, 1e-9, "ANCOVA R2");
    assert_approx_eq(rs3.lookup_scalar("Group F", None).unwrap(), 1_089.881_41, 1e-4, 1e-5, "Type III Group F");
    assert_approx_eq(rs3.lookup_scalar("Group P value", None).unwrap(), 3.343_4e-15, 1e-18, 1e-3, "Type III Group P");

    let slopes_tab = rs3.tabs.iter().find(|t| t.id == "ancova-covariate-slopes").unwrap();
    assert_approx_eq(cell_num(&slopes_tab.rows[0][1]), 3.175_751_789_889, 1e-8, 1e-8, "X1 slope");
    assert_approx_eq(cell_num(&slopes_tab.rows[0][2]), 0.070_699_609_161, 1e-8, 1e-8, "X1 slope SE");
    assert_approx_eq(cell_num(&slopes_tab.rows[1][1]), 1.028_275_767_382, 1e-8, 1e-8, "X2 slope");
    assert_approx_eq(cell_num(&slopes_tab.rows[1][2]), 0.078_840_658_984, 1e-8, 1e-8, "X2 slope SE");

    let emm_tab = rs3.tabs.iter().find(|t| t.id == "ancova-adjusted-means").unwrap();
    for (row_idx, (exp_emm, exp_se)) in
        [(31.529_312_478_643, 0.202_001_140_740), (37.711_270_408_730, 0.221_817_443_836), (44.352_539_012_070, 0.186_574_419_839)]
            .into_iter()
            .enumerate()
    {
        assert_approx_eq(cell_num(&emm_tab.rows[row_idx][2]), exp_emm, 1e-8, 1e-8, &format!("EMM[{row_idx}]"));
        assert_approx_eq(cell_num(&emm_tab.rows[row_idx][3]), exp_se, 1e-8, 1e-8, &format!("EMM SE[{row_idx}]"));
    }

    let hom_tab = rs3.tabs.iter().find(|t| t.id == "ancova-homogeneity").unwrap();
    assert_approx_eq(cell_num(&hom_tab.rows[0][3]), 4.780_7, 1e-4, 1e-4, "Homogeneity F");
    assert_approx_eq(cell_p(&hom_tab.rows[0][4]), 0.024_09, 1e-4, 1e-3, "Homogeneity P");

    let mc_tab = rs3.tabs.iter().find(|t| t.id == "ancova-posthoc").unwrap();
    let expected_pairs = [
        (-6.181_957_930_087, 0.301_326_973_222, 2.753_955_253_848e-11),
        (-12.823_226_533_427, 0.275_211_018_191, 2.240_465_979_374e-15),
        (-6.641_268_603_339, 0.290_458_529_738, 1.394_428_502_385e-11),
    ];
    for (idx, (ediff, ese, eholm)) in expected_pairs.into_iter().enumerate() {
        assert_approx_eq(cell_num(&mc_tab.rows[idx][0]), ediff, 1e-8, 1e-8, &format!("ANCOVA pair {idx} diff"));
        assert_approx_eq(cell_num(&mc_tab.rows[idx][1]), ese, 1e-8, 1e-8, &format!("ANCOVA pair {idx} SE"));
        assert_approx_eq(cell_p(&mc_tab.rows[idx][5]), eholm, 1e-18, 1e-6, &format!("ANCOVA pair {idx} Holm p"));
    }

    // 2. Type I sequential ANCOVA (covariates-first order: base R `stats::anova(lm(y ~ x1c + x2c + grp))`)
    let spec_t1 = AnalysisSpec::new(
        SheetId::new("res-anc-t1"),
        sheet.id.clone(),
        AnalysisKind::Ancova(AncovaSpec {
            response_column: 3,
            group_column: 0,
            covariate_columns: vec![1, 2],
            ss_type: SumOfSquaresType::TypeI,
            test_homogeneity_of_slopes: false,
            ..AncovaSpec::default()
        }),
    )
    .unwrap();
    let rs1 = run_analysis(&sheet, &spec_t1).unwrap();
    assert_approx_eq(rs1.lookup_scalar("Group F", None).unwrap(), 1_089.881_41, 1e-4, 1e-5, "Type I Group F");
    let tbl1 = rs1.tabs.iter().find(|t| t.id == "ancova-table").unwrap();
    assert_approx_eq(cell_num(&tbl1.rows[0][0]), 783.043_869_095_60, 1e-7, 1e-8, "Type I X1 SS");
    assert_approx_eq(cell_num(&tbl1.rows[1][0]), 50.694_418_729_72, 1e-7, 1e-8, "Type I X2 SS");
    assert_approx_eq(cell_num(&tbl1.rows[2][0]), 528.390_417_301_49, 1e-7, 1e-8, "Type I Group SS");
    assert_approx_eq(cell_num(&tbl1.rows[3][0]), 3.151_294_873_188, 1e-9, 1e-9, "Type I Residual SS");
}

#[test]
fn d1_oracle_one_way_anova_duncan_and_holm_bonferroni_match_r_4_5_2() {
    let groups = [
        ("A", [9.2, 9.8, 10.1, 10.4, 10.5]),
        ("B", [9.8, 10.3, 10.7, 11.0, 11.2]),
        ("C", [10.6, 11.1, 11.5, 11.8, 12.0]),
        ("D", [11.3, 11.8, 12.1, 12.5, 12.8]),
    ];
    let mut ct = ColumnTable::new(ColumnDesignHint::default(), groups.len(), 5).unwrap();
    for (ci, (name, vals)) in groups.iter().enumerate() {
        ct.data_sets[ci].title = String::from(*name);
        for (ri, &v) in vals.iter().enumerate() {
            ct.data_sets[ci].cells[ri][0] = Cell::number(v);
        }
    }
    let sheet = DataSheet::new(SheetId::new("col-dunc"), "Duncan & Holm", TableArchetype::Column(ct)).unwrap();

    // 1. Holm-Bonferroni full One-Way ANOVA pipeline
    let res_holm = run_analysis(
        &sheet,
        &AnalysisSpec::new(
            SheetId::new("res-holm"),
            sheet.id.clone(),
            AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                method: OneWayMethod::OrdinaryAnova,
                multiplicity: MultiplicitySpec { method: MultiplicityMethod::HolmBonferroni, threshold: 0.05, ..MultiplicitySpec::default() },
                ..OneWayAnovaSpec::default()
            }),
        )
        .unwrap(),
    )
    .unwrap();
    let exp_holm = [
        0.130_364_489_961_270_5,
        0.004_492_344_893_542_068,
        0.000_124_579_421_975_506_5,
        0.113_752_031_022_495_7,
        0.003_103_276_985_034_754,
        0.130_364_489_961_270_5,
    ];
    for (idx, &ep) in exp_holm.iter().enumerate() {
        assert_approx_eq(res_holm.pairwise_comparisons[idx].raw_p_or_q, ep, 1e-13, 1e-8, &format!("Holm[{idx}]"));
    }

    // 2. Duncan multiple-range test full One-Way ANOVA pipeline
    let res_dunc = run_analysis(
        &sheet,
        &AnalysisSpec::new(
            SheetId::new("res-dunc"),
            sheet.id.clone(),
            AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                method: OneWayMethod::OrdinaryAnova,
                multiplicity: MultiplicitySpec { method: MultiplicityMethod::Duncan, threshold: 0.05, ..MultiplicitySpec::default() },
                ..OneWayAnovaSpec::default()
            }),
        )
        .unwrap(),
    )
    .unwrap();
    let exp_dunc = [
        1.090_493_837_813_707e-1,
        1.522_734_795_097_236e-3,
        3.697_790_725_754_047e-5,
        3.791_734_367_436_927e-2,
        8.490_752_030_241_3e-4,
        6.518_224_498_081_26e-2,
    ];
    for (idx, &ep) in exp_dunc.iter().enumerate() {
        assert_approx_eq(res_dunc.pairwise_comparisons[idx].raw_p_or_q, ep, 1e-12, 1e-5, &format!("Duncan[{idx}]"));
    }
}
