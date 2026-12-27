//! Base R 4.6.1 D1 integration oracles for General ANCOVA, Duncan multiple-range, and Holm-Bonferroni.
//! Reproduce reference numbers with `crates/stats/tests/reference/ancova_posthoc_oracles.R`.

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, AncovaSpec, Cell, ColumnDesignHint, ColumnTable, DataSheet, MultipleVariablesTable, MultiplicityMethod,
    MultiplicitySpec, OneWayAnovaSpec, OneWayMethod, ResultCell, SheetId, SumOfSquaresType, TableArchetype, VariableRole,
};
use curvebook_stats_anova::run_anova_analysis;
use curvebook_testkit::oracle::CaseFile;

fn load_ancova_posthoc_oracles() -> CaseFile {
    CaseFile::from_json_str(
        "crates/stats/tests/oracles/ancova_posthoc_oracles.json",
        include_str!("../../../stats/tests/oracles/ancova_posthoc_oracles.json"),
    )
    .expect("valid R 4.6.1 ANCOVA/post-hoc oracle case file")
}

fn cell_num(cell: &ResultCell) -> f64 {
    cell.as_f64().unwrap_or_else(|| panic!("expected numeric cell, got {cell:?}"))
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
    let oracles = load_ancova_posthoc_oracles();
    let case_id = "ancova_general_3group_2cov";
    let case = oracles.case(case_id).unwrap();
    let grp_col = case.input_str_vec(&oracles.file, "group").unwrap();
    let x1_col = case.input_f64_vec(&oracles.file, "x1").unwrap();
    let x2_col = case.input_f64_vec(&oracles.file, "x2").unwrap();
    let y_col = case.input_f64_vec(&oracles.file, "y").unwrap();

    let mut mv = MultipleVariablesTable::new(4, grp_col.len()).unwrap();
    mv.variables[0].title = String::from("Group");
    mv.variables[0].lock_role(VariableRole::Categorical);
    mv.variables[1].title = String::from("X1");
    mv.variables[2].title = String::from("X2");
    mv.variables[3].title = String::from("Y");
    for r in 0..grp_col.len() {
        mv.variables[0].cells[r] = Cell::text(&grp_col[r]);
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
    let rs3 = run_anova_analysis(&sheet, &spec_t3).unwrap();

    let slopes_tab = rs3.tabs.iter().find(|t| t.id == "ancova-covariate-slopes").unwrap();
    let emm_tab = rs3.tabs.iter().find(|t| t.id == "ancova-adjusted-means").unwrap();
    let hom_tab = rs3.tabs.iter().find(|t| t.id == "ancova-homogeneity").unwrap();
    let mc_tab = rs3.tabs.iter().find(|t| t.id == "ancova-posthoc").unwrap();

    let emm: Vec<f64> = (0..3).map(|i| cell_num(&emm_tab.rows[i][2])).collect();
    let emm_se: Vec<f64> = (0..3).map(|i| cell_num(&emm_tab.rows[i][3])).collect();
    let pair_diff: Vec<f64> = (0..3).map(|i| cell_num(&mc_tab.rows[i][0])).collect();
    let pair_se: Vec<f64> = (0..3).map(|i| cell_num(&mc_tab.rows[i][1])).collect();
    let pair_holm_p: Vec<f64> = (0..3).map(|i| cell_p(&mc_tab.rows[i][5])).collect();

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
    let rs1 = run_anova_analysis(&sheet, &spec_t1).unwrap();
    let tbl1 = rs1.tabs.iter().find(|t| t.id == "ancova-table").unwrap();

    oracles.assert_case(
        case_id,
        &[
            ("residual_ms", rs3.lookup_scalar("Residual MS", None).unwrap().into()),
            ("residual_df", rs3.lookup_scalar("Residual df", None).unwrap().into()),
            ("r_squared", rs3.lookup_scalar("R squared", None).unwrap().into()),
            ("type3_group_f", rs3.lookup_scalar("Group F", None).unwrap().into()),
            ("type3_group_p", rs3.lookup_scalar("Group P value", None).unwrap().into()),
            ("x1_slope", cell_num(&slopes_tab.rows[0][1]).into()),
            ("x1_slope_se", cell_num(&slopes_tab.rows[0][2]).into()),
            ("x2_slope", cell_num(&slopes_tab.rows[1][1]).into()),
            ("x2_slope_se", cell_num(&slopes_tab.rows[1][2]).into()),
            ("emm", emm.into()),
            ("emm_se", emm_se.into()),
            ("homogeneity_f", cell_num(&hom_tab.rows[0][3]).into()),
            ("homogeneity_p", cell_p(&hom_tab.rows[0][4]).into()),
            ("pair_diff", pair_diff.into()),
            ("pair_se", pair_se.into()),
            ("pair_holm_p", pair_holm_p.into()),
            ("type1_group_f", rs1.lookup_scalar("Group F", None).unwrap().into()),
            ("type1_x1_ss", cell_num(&tbl1.rows[0][0]).into()),
            ("type1_x2_ss", cell_num(&tbl1.rows[1][0]).into()),
            ("type1_group_ss", cell_num(&tbl1.rows[2][0]).into()),
            ("type1_resid_ss", cell_num(&tbl1.rows[3][0]).into()),
        ],
    );

    // CB-1303: ANCOVA with unadjusted Fisher's LSD must label Marginal CI, Unadjusted P, and SP8.6 footnote.
    let spec_lsd = AnalysisSpec::new(
        SheetId::new("res-anc-lsd"),
        sheet.id.clone(),
        AnalysisKind::Ancova(AncovaSpec {
            response_column: 3,
            group_column: 0,
            covariate_columns: vec![1, 2],
            ss_type: SumOfSquaresType::TypeIII,
            test_homogeneity_of_slopes: false,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::FisherLsd, threshold: 0.05, ..MultiplicitySpec::default() },
            ..AncovaSpec::default()
        }),
    )
    .unwrap();
    let rs_lsd = run_anova_analysis(&sheet, &spec_lsd).unwrap();
    let lsd_tab = rs_lsd.tabs.iter().find(|t| t.id == "ancova-posthoc").unwrap();
    assert!(lsd_tab.column_headers.iter().any(|h| h == "Unadjusted P"), "headers={:?}", lsd_tab.column_headers);
    assert!(lsd_tab.column_headers.iter().any(|h| h == "95% Marginal CI of Diff."), "headers={:?}", lsd_tab.column_headers);
    let lsd_notes = lsd_tab.footnotes.join(" ");
    assert!(
        lsd_notes.contains("Expected false positives under the universal null"),
        "expected SP8.6 family footnote on ANCOVA FisherLsd tab: {lsd_notes}"
    );
}

#[test]
fn d1_oracle_one_way_anova_duncan_and_holm_bonferroni_match_r_4_5_2() {
    let oracles = load_ancova_posthoc_oracles();
    let case_id = "one_way_anova_duncan_and_holm_4group";
    let case = oracles.case(case_id).unwrap();
    let groups = [
        ("A", case.input_f64_vec(&oracles.file, "a").unwrap()),
        ("B", case.input_f64_vec(&oracles.file, "b").unwrap()),
        ("C", case.input_f64_vec(&oracles.file, "c").unwrap()),
        ("D", case.input_f64_vec(&oracles.file, "d").unwrap()),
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
    let res_holm = run_anova_analysis(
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
    let actual_holm: Vec<f64> = res_holm.pairwise_comparisons.iter().map(|p| p.raw_p_or_q).collect();

    // 2. Duncan multiple-range test full One-Way ANOVA pipeline
    let res_dunc = run_anova_analysis(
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
    let actual_dunc: Vec<f64> = res_dunc.pairwise_comparisons.iter().map(|p| p.raw_p_or_q).collect();

    oracles.assert_case(case_id, &[("holm_p", actual_holm.into()), ("duncan_p", actual_dunc.into())]);
}
