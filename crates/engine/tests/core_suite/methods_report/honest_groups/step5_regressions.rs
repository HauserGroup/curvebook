//! Step 5 Lane 2 regression guards for `honest-methods`:
//! `F35` (FullReport stored-results stars), `F36` (`MultipleRowTTests` lead alpha),
//! `F37` (Unstructured RM shrinkage fallback), `F41` (Factorial 2-level `Scheffe -> Sidak`),
//! `F42` (`Dunnett -> SMM` fallback prose), `F43` (MV 3-way RM order override),
//! `F46` (pre-summarized `OneSampleT` single-col & `Dirty` multi-col),
//! `F47` (`MixedExactAndAsymptotic` & multi-col TOST/JZS BF Column-1 scope),
//! `F52` siblings (`Glass's delta` SD=0, run-blocked replicate averaging + `LinearTrend`,
//! `PValueStack` unstarred FDR lead), and `F58a` (CLD prose gating on skipped figures).

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, BlandAltmanSpec, Cell, ColumnDesignHint, ColumnTable, ContingencyMethod, ContingencySpec, DataSheet,
    FactorialAnovaSpec, GraphKind, GraphSheet, GroupedArrangement, MultipleRowTestsSpec, MultiplicityMethod, MultiplicitySpec, OneWayAnovaSpec,
    OneWayMethod, PValueFormat, PValueStackMethod, PValueStackSpec, PairwiseDisplayMode, ProjectDocument, RepeatedMeasuresDesign, ResidualCovariance,
    ResultStatus, ResultTabKind, RmSphericityCorrection, RocSpec, RuntimePValueMethod, SubcolumnMode, SumOfSquaresType, TableArchetype,
    TwoGroupMethod, TwoGroupSpec,
};
use curvebook_engine::methods_report::{ReportFormat, ReportScope, generate_methods_report_with_scope};
use curvebook_math::ConfidenceLevel;

use super::*;

#[test]
fn honest_groups_step5_f35_f36_full_report_stars_and_multiple_row_lead_alpha() {
    let mut session = Session::new();

    // 1. F35a: 99% CI FWER OneWayAnova (TukeyHsd, default mult.threshold = 0.05) with show_significance_stars = true.
    // Choose 3 groups with a pairwise adjusted P in (0.01, 0.05) so 0.01 vs 0.05 produces different stars.
    create_col_table_f64(
        &mut session,
        "f35-aov",
        "UnpairedReplicates",
        &[
            ("Ctrl", &[10.0, 11.2, 9.5, 10.8, 10.1, 10.4]),
            ("Mid", &[11.0, 12.0, 10.6, 11.8, 11.2, 11.4]),
            ("High", &[16.0, 17.2, 15.8, 16.5, 16.9, 16.2]),
        ],
    );
    let mut aov_spec = AnalysisSpec::new(
        "res-f35-aov",
        "f35-aov",
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::OrdinaryAnova,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::TukeyHsd, threshold: 0.05, ..Default::default() },
            ..Default::default()
        }),
    )
    .expect("aov spec");
    aov_spec.confidence_level = ConfidenceLevel::from_percent(99.0).expect("99%");
    aov_spec.show_significance_stars = true;
    aov_spec.p_value_format = PValueFormat::FourDecimal;
    ok_cmd(&mut session, "analysis.run", json!({ "spec": aov_spec, "overwrite": true }));

    let full_aov = generate_public_report(&mut session, "res-f35-aov", "plain", "full");
    let sheet_aov = rs(&session, "res-f35-aov");
    let mc_tab = sheet_aov.tabs.iter().find(|t| t.kind == ResultTabKind::MultipleComparisons).expect("mc tab");
    let adj_col = mc_tab.column_headers.iter().position(|h| h.contains("Adjusted P")).expect("Adjusted P col");
    let sig_col = mc_tab.column_headers.iter().position(|h| h == "Significant").expect("Significant col");
    let mut checked_boundary_pair = false;
    for row in &mc_tab.rows {
        if let (Some(ResultCell::PValue { raw, formatted, .. }), Some(ResultCell::Boolean(sig))) = (row.get(adj_col), row.get(sig_col))
            && *raw > 0.01
            && *raw < 0.05
        {
            assert!(!sig, "at 99% CI (alpha=0.01), adj_p={raw} must not be marked Significant");
            assert!(
                full_aov.contains(&format!("{formatted} (ns)")),
                "F35a: FullReport must render {formatted} (ns) at executed alpha=0.01, not (*):\n{full_aov}"
            );
            assert!(
                !full_aov.contains(&format!("{formatted} (*)")),
                "F35a: FullReport falsely rewrote {formatted} to (*) using raw threshold 0.05:\n{full_aov}"
            );
            checked_boundary_pair = true;
        }
    }
    assert!(checked_boundary_pair, "fixture must produce a pairwise adj_p in (0.01, 0.05)");

    // 2. F35b: Multi-column OneSampleT with BH FDR Q = 0.10 at 95% CI, show_significance_stars = true.
    create_col_table_f64(
        &mut session,
        "f35-1s",
        "UnpairedReplicates",
        &[("ColA", &[0.1, 0.5, 0.9, 1.3, 1.7, 2.1]), ("ColB", &[0.4, 1.1, 1.6, 2.0, 2.8, 3.2]), ("ColC", &[1.0, 1.5, 2.0, 2.5, 3.0, 3.5])],
    );
    let mut os_spec = AnalysisSpec::new(
        "res-f35-1s",
        "f35-1s",
        AnalysisKind::TwoGroupComparison(TwoGroupSpec {
            method: TwoGroupMethod::OneSampleT { hypothetical: 0.0 },
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::BenjaminiHochbergFdr, threshold: 0.10, ..Default::default() },
            ..Default::default()
        }),
    )
    .expect("one-sample spec");
    os_spec.selected_data_sets = vec![0, 1, 2];
    os_spec.show_significance_stars = true;
    os_spec.p_value_format = PValueFormat::FourDecimal;
    ok_cmd(&mut session, "analysis.run", json!({ "spec": os_spec, "overwrite": true }));
    // Verify with a controlled q in (0.05, 0.10) on the FullReport table renderer so stars use Q = 0.10 (not default 0.05).
    let mut doc_1s = session.document().clone();
    let rs_1s = doc_1s.result_sheet_mut(&SheetId::new("res-f35-1s")).expect("res-f35-1s");
    let tab_1s = rs_1s.tabs.first_mut().expect("one-sample tab");
    let fdr_row_idx = tab_1s.row_labels.iter().position(|l| l.to_ascii_lowercase().contains("fdr")).expect("FDR q row");
    tab_1s.rows[fdr_row_idx][0] = ResultCell::PValue { raw: 0.08, formatted: String::from("0.0800"), stars: String::from("*") };
    let full_1s = generate_methods_report_with_scope(&doc_1s, &SheetId::new("res-f35-1s"), ReportFormat::PlainText, ReportScope::FullReport)
        .expect("1s report");
    assert!(full_1s.contains("0.0800 (*)"), "F35b: OneSampleT BH FDR Q=0.10 must render 0.0800 (*) in FullReport:\n{full_1s}");
    assert!(!full_1s.contains("0.0800 (ns)"), "F35b: OneSampleT BH FDR Q=0.10 must not downgrade 0.0800 to (ns):\n{full_1s}");

    // 3. F35c + F36: MultipleRowTTests non-FDR (None & HolmBonferroni) at conf=99%, threshold=0.05, stars=true
    //    AND FDR (BH) at conf=99%, Q=0.10, stars=true (must NEVER print Q=0.1 as alpha=0.1!).
    create_grouped_table(
        &mut session,
        "f36-mr",
        &["Gene1", "Gene2", "Gene3"],
        &[
            (
                "Ctrl",
                &[
                    &[Some(10.0), Some(10.4), Some(9.8), Some(10.2)],
                    &[Some(5.0), Some(5.2), Some(4.8), Some(5.1)],
                    &[Some(8.0), Some(8.5), Some(7.6), Some(8.2)],
                ],
            ),
            (
                "Drug",
                &[
                    &[Some(11.1), Some(11.4), Some(10.6), Some(10.9)],
                    &[Some(5.1), Some(5.3), Some(4.9), Some(5.0)],
                    &[Some(14.0), Some(14.4), Some(13.8), Some(14.2)],
                ],
            ),
        ],
    );
    let mut mr_none = AnalysisSpec::new(
        "res-f36-mr-none",
        "f36-mr",
        AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec {
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::None, threshold: 0.05, ..Default::default() },
            ..Default::default()
        }),
    )
    .expect("mr none");
    mr_none.confidence_level = ConfidenceLevel::from_percent(99.0).expect("99%");
    mr_none.show_significance_stars = true;
    mr_none.p_value_format = PValueFormat::FourDecimal;
    ok_cmd(&mut session, "analysis.run", json!({ "spec": mr_none, "overwrite": true }));
    let mr_none_methods = generate_public_report(&mut session, "res-f36-mr-none", "plain", "methods");
    let mr_none_full = generate_public_report(&mut session, "res-f36-mr-none", "plain", "full");
    for (scope, txt) in [("methods", &mr_none_methods), ("full", &mr_none_full)] {
        assert!(txt.contains("99% confidence intervals"), "F36 ({scope}) must preserve 99% CI level:\n{txt}");
        assert!(txt.contains("alpha = 0.05"), "F36 ({scope}) must declare screening alpha = 0.05:\n{txt}");
        assert!(!txt.contains("alpha = 0.01"), "F36 ({scope}) must not contradict threshold 0.05 with alpha = 0.01:\n{txt}");
    }

    let mut mr_fdr = AnalysisSpec::new(
        "res-f36-mr-fdr",
        "f36-mr",
        AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec {
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::BenjaminiHochbergFdr, threshold: 0.10, ..Default::default() },
            ..Default::default()
        }),
    )
    .expect("mr fdr");
    mr_fdr.confidence_level = ConfidenceLevel::from_percent(99.0).expect("99%");
    mr_fdr.show_significance_stars = true;
    ok_cmd(&mut session, "analysis.run", json!({ "spec": mr_fdr, "overwrite": true }));
    let mr_fdr_methods = generate_public_report(&mut session, "res-f36-mr-fdr", "plain", "methods");
    assert!(mr_fdr_methods.contains("Q = 0.1"), "F36 FDR must state Q = 0.1:\n{mr_fdr_methods}");
    assert!(!mr_fdr_methods.contains("alpha = 0.1"), "F36 FDR must NEVER print FDR Q = 0.1 as alpha = 0.1:\n{mr_fdr_methods}");
}

#[test]
fn honest_groups_step5_f62_raw_p_star_parity_between_result_sheet_and_full_report() {
    let mut session = Session::new();

    // F62a: Live ResultSheet == FullReport star parity for MultipleRowTTests FWER (HolmBonferroni, 99% CI, threshold = 0.05):
    //       Engine contract (contracts_and_guards.rs:458): Raw P & Minimum raw P star at conf.alpha() = 0.01, Adjusted P stars at threshold = 0.05.
    create_grouped_table(
        &mut session,
        "f62-mr-live",
        &["BoundaryGene", "NullGene"],
        &[
            ("Ctrl", &[&[Some(10.0), Some(11.1), Some(9.6), Some(10.5)], &[Some(5.0), Some(5.4), Some(4.7), Some(5.1)]]),
            ("Drug", &[&[Some(11.3), Some(12.2), Some(10.9), Some(11.8)], &[Some(5.1), Some(5.3), Some(4.9), Some(5.0)]]),
        ],
    );
    let mut mr_holm = AnalysisSpec::new(
        "res-f62-mr-holm",
        "f62-mr-live",
        AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec {
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::HolmBonferroni, threshold: 0.05, ..Default::default() },
            ..Default::default()
        }),
    )
    .expect("mr holm");
    mr_holm.confidence_level = ConfidenceLevel::from_percent(99.0).expect("99%");
    mr_holm.show_significance_stars = true;
    mr_holm.p_value_format = PValueFormat::FourDecimal;
    ok_cmd(&mut session, "analysis.run", json!({ "spec": mr_holm, "overwrite": true }));
    let mr_holm_methods = generate_public_report(&mut session, "res-f62-mr-holm", "plain", "methods");
    let mr_holm_full = generate_public_report(&mut session, "res-f62-mr-holm", "plain", "full");
    for (scope, txt) in [("methods", &mr_holm_methods), ("full", &mr_holm_full)] {
        assert!(txt.contains("99% confidence intervals"), "F62a ({scope}) must preserve 99% CI:\n{txt}");
        assert!(txt.contains("alpha = 0.05"), "F62a ({scope}) must state alpha = 0.05:\n{txt}");
    }
    let rs_mr_holm = rs(&session, "res-f62-mr-holm");
    let cmp_tab = rs_mr_holm.tabs.iter().find(|t| t.kind == ResultTabKind::MultipleComparisons).expect("mr cmp tab");
    let raw_col = cmp_tab.column_headers.iter().position(|h| h == "Raw P").expect("Raw P col");
    let adj_col = cmp_tab.column_headers.iter().position(|h| h.contains("Adjusted P")).expect("Adjusted P col");
    let mut saw_mr_boundary = false;
    for row in &cmp_tab.rows {
        if let Some(ResultCell::PValue { raw, formatted, stars }) = row.get(raw_col) {
            let expected = format!("{formatted} ({stars})");
            assert!(mr_holm_full.contains(&expected), "F62a: FullReport Raw P must match ResultSheet `{expected}` (raw={raw}):\n{mr_holm_full}");
            if *raw > 0.01 && *raw < 0.05 {
                assert_eq!(stars, "ns", "F62a engine contract: Raw P at 99% CI (alpha=0.01) is ns");
                saw_mr_boundary = true;
            }
        }
        if let Some(ResultCell::PValue { formatted, stars, .. }) = row.get(adj_col) {
            let expected = format!("{formatted} ({stars})");
            assert!(mr_holm_full.contains(&expected), "F62a: FullReport Adjusted P must match ResultSheet `{expected}`:\n{mr_holm_full}");
        }
    }
    assert!(saw_mr_boundary, "F62a fixture must produce a live Raw P in (0.01, 0.05)");

    // F62b: Live ResultSheet == FullReport star parity for OneWayAnova BH FDR (95% CI, Q = 0.10):
    //       Engine contract (anova_strata_and_lsmeans.rs:311): MultipleComparisons Raw P & FDR q both star at Q = 0.10.
    create_col_table_f64(
        &mut session,
        "f62-aov-fdr",
        "UnpairedReplicates",
        &[("G1", &[10.0, 11.2, 9.5, 10.8, 10.1, 10.4]), ("G2", &[10.6, 11.6, 10.2, 11.4, 10.9, 11.0]), ("G3", &[16.0, 17.2, 15.8, 16.5, 16.9, 16.2])],
    );
    let mut aov_fdr_spec = AnalysisSpec::new(
        "res-f62-aov-fdr",
        "f62-aov-fdr",
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::OrdinaryAnova,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::BenjaminiHochbergFdr, threshold: 0.10, ..Default::default() },
            ..Default::default()
        }),
    )
    .expect("aov fdr");
    aov_fdr_spec.show_significance_stars = true;
    aov_fdr_spec.p_value_format = PValueFormat::FourDecimal;
    ok_cmd(&mut session, "analysis.run", json!({ "spec": aov_fdr_spec, "overwrite": true }));
    let aov_fdr_full = generate_public_report(&mut session, "res-f62-aov-fdr", "plain", "full");
    let rs_aov_fdr = rs(&session, "res-f62-aov-fdr");
    let fdr_mc_tab = rs_aov_fdr.tabs.iter().find(|t| t.kind == ResultTabKind::MultipleComparisons).expect("fdr mc tab");
    let fdr_raw_col = fdr_mc_tab.column_headers.iter().position(|h| h == "Raw P").expect("Raw P col");
    let mut saw_fdr_raw_boundary = false;
    for row in &fdr_mc_tab.rows {
        if let Some(ResultCell::PValue { raw, formatted, stars }) = row.get(fdr_raw_col) {
            let expected = format!("{formatted} ({stars})");
            assert!(aov_fdr_full.contains(&expected), "F62b: FullReport FDR Raw P must match ResultSheet `{expected}` (raw={raw}):\n{aov_fdr_full}");
            if *raw > 0.05 && *raw < 0.10 {
                assert_eq!(stars, "*", "F62b engine contract: FDR MultipleComparisons Raw P in (0.05, 0.10) stars at Q=0.10");
                saw_fdr_raw_boundary = true;
            }
        }
    }
    assert!(saw_fdr_raw_boundary, "F62b fixture must produce a live Raw P in (0.05, 0.10)");
}

#[test]
fn honest_groups_step5_f37_unstructured_rm_shrinkage_fallback_honesty() {
    let mut session = Session::new();

    // 1. OneWayAnova RM + LognormalRM with Unstructured covariance on n = 2 subjects x 4 conditions triggers shrinkage fallback.
    create_col_table_f64(
        &mut session,
        "f37-ow",
        "PairedRepeatedMeasures",
        &[("T0", &[10.0, 14.0]), ("T1", &[12.0, 15.5]), ("T2", &[15.0, 18.0]), ("T3", &[17.5, 21.0])],
    );
    for (res_id, method) in [
        ("res-f37-ow-rm", OneWayMethod::RepeatedMeasures { geisser_greenhouse: false }),
        ("res-f37-ow-ln", OneWayMethod::LognormalRepeatedMeasures { geisser_greenhouse: false }),
    ] {
        let spec = AnalysisSpec::new(
            res_id,
            "f37-ow",
            AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                method,
                mixed_effects_reml: true,
                residual_covariance: ResidualCovariance::Unstructured,
                multiplicity: MultiplicitySpec { method: MultiplicityMethod::HolmSidak, ..Default::default() },
                ..Default::default()
            }),
        )
        .expect("ow unstructured spec");
        ok_cmd(&mut session, "analysis.run", json!({ "spec": spec, "overwrite": true }));
        let sheet = rs(&session, res_id);
        assert!(
            sheet.tabs.iter().any(|t| t.title.contains("REML Not Fitted")),
            "{res_id}: expected shrinkage fallback tab (`REML Not Fitted`), got {:?}",
            sheet.tabs.iter().map(|t| &t.title).collect::<Vec<_>>()
        );
        let methods = generate_public_report(&mut session, res_id, "plain", "methods");
        let full = generate_public_report(&mut session, res_id, "plain", "full");
        for (scope, txt) in [("methods", methods.as_str()), ("full", full.split("Stored Results Summary").next().unwrap_or(full.as_str()))] {
            assert!(
                txt.contains("shrinkage fallback") && txt.contains("conservative between-subject denominator degrees of freedom"),
                "F37 ({res_id}/{scope}): must disclose SPD shrinkage fallback:\n{txt}"
            );
            assert!(
                !txt.contains("mixed-effects REML model with unstructured residual covariance"),
                "F37 ({res_id}/{scope}): must NOT falsely claim unstructured REML fitted:\n{txt}"
            );
            assert!(
                txt.contains("Kenward-Roger/Satterthwaite degrees of freedom were omitted"),
                "F37 ({res_id}/{scope}): must disclose KR/Satterthwaite df omission:\n{txt}"
            );
        }
    }

    // 2. FactorialAnova RM with Unstructured covariance on n = 2 subjects x (2x3) triggers shrinkage fallback.
    create_grouped_table(
        &mut session,
        "f37-fac",
        &["Low", "High"],
        &[
            ("T0", &[&[Some(10.0), Some(14.0)], &[Some(12.0), Some(16.0)]]),
            ("T1", &[&[Some(11.5), Some(15.2)], &[Some(14.5), Some(18.1)]]),
            ("T2", &[&[Some(13.0), Some(17.0)], &[Some(16.8), Some(20.4)]]),
        ],
    );
    let fac_spec = AnalysisSpec::new(
        "res-f37-fac",
        "f37-fac",
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            repeated_measures: RepeatedMeasuresDesign::BothFactorsMatched,
            mixed_effects_reml: true,
            residual_covariance: ResidualCovariance::Unstructured,
            compute_effect_sizes: true,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::None, ..Default::default() },
            ..Default::default()
        }),
    )
    .expect("fac unstructured spec");
    ok_cmd(&mut session, "analysis.run", json!({ "spec": fac_spec, "overwrite": true }));
    let fac_sheet = rs(&session, "res-f37-fac");
    assert!(fac_sheet.tabs.iter().any(|t| t.title.contains("REML Not Fitted")), "expected FactorialAnova shrinkage fallback tab");
    let fac_methods = generate_public_report(&mut session, "res-f37-fac", "plain", "methods");
    assert!(
        fac_methods.contains("shrinkage fallback")
            && fac_methods.contains("Effect sizes are not reported for regularized covariance shrinkage fallback"),
        "F37 factorial must disclose shrinkage fallback and omitted effect sizes:\n{fac_methods}"
    );
    assert!(
        !fac_methods.contains("estimated by Cholesky restricted maximum likelihood (REML)"),
        "F37 factorial must NOT falsely claim Cholesky REML:\n{fac_methods}"
    );
    assert!(
        !fac_methods.contains("Partial eta-squared and eta-squared effect sizes were calculated"),
        "F37 factorial must NOT falsely claim partial eta-squared:\n{fac_methods}"
    );
}

#[test]
fn honest_groups_step5_f41_f42_f43_factorial_overrides_and_dunnett_smm() {
    let mut session = Session::new();
    let mut findings = Vec::new();

    // 1. F41a: 2x2 FactorialAnova with Scheffe (Standard) -> marginal-means tabs use Scheffe while BOTH
    //    2-level simple-effect tabs substitute Sidak -> prose must disclose the Sidak substitution; and if ALL
    //    MC tabs substituted Sidak, prose must report Sidak without affirmatively claiming Scheffe ran!
    create_grouped_table(
        &mut session,
        "f41-2x2",
        &["Veh", "Drug"],
        &[
            ("WT", &[&[Some(10.0), Some(10.8), Some(9.6)], &[Some(14.0), Some(14.6), Some(13.8)]]),
            ("KO", &[&[Some(11.0), Some(11.5), Some(10.7)], &[Some(19.0), Some(19.8), Some(18.5)]]),
        ],
    );
    let spec_2x2 = AnalysisSpec::new(
        "res-f41-2x2",
        "f41-2x2",
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            comparison_family_mode: curvebook_doc::FactorialComparisonFamilyMode::Standard,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::Scheffe, ..Default::default() },
            ..Default::default()
        }),
    )
    .expect("2x2 scheffe");
    ok_cmd(&mut session, "analysis.run", json!({ "spec": spec_2x2, "overwrite": true }));
    let txt_2x2 = generate_public_report(&mut session, "res-f41-2x2", "plain", "methods");
    let full_2x2 = generate_public_report(&mut session, "res-f41-2x2", "plain", "full");
    for (scope, rep) in [("methods", &txt_2x2), ("full", &full_2x2)] {
        let vs = curvebook_testkit::metamorphic::check_methods_report_honesty(rs(&session, "res-f41-2x2"), rep);
        assert!(vs.is_empty(), "F41a ({scope}) testkit violations: {vs:?}");
    }
    assert!(
        txt_2x2.contains("Sidak FWER correction was substituted"),
        "F41a 2x2 Standard must disclose Sidak substitution for 2-level simple effects:\n{txt_2x2}"
    );
    // All-Sidak-substituted MC tabs (keep only the simple-effect tabs): must report Sidak without claiming Scheffe.
    let mut doc_all_sidak = session.document().clone();
    let rs_all_sidak = doc_all_sidak.result_sheet_mut(&SheetId::new("res-f41-2x2")).expect("res-f41-2x2");
    rs_all_sidak.tabs.retain(|t| t.kind != ResultTabKind::MultipleComparisons || t.id.contains("simple"));
    let txt_all_sidak =
        generate_methods_report_with_scope(&doc_all_sidak, &SheetId::new("res-f41-2x2"), ReportFormat::PlainText, ReportScope::Methods)
            .expect("all sidak");
    assert!(txt_all_sidak.contains("Sidak") && txt_all_sidak.contains("automatically substituted"), "F41a all-Sidak:\n{txt_all_sidak}");
    assert!(!txt_all_sidak.contains("Scheff"), "F41a all-Sidak must not claim Scheffe ran:\n{txt_all_sidak}");

    // 2. F41b: 2x3 FactorialAnova with Scheffe (Standard simple effects) -> 2-level factor uses Sidak, 3-level factor uses Scheffe.
    create_grouped_table(
        &mut session,
        "f41-2x3",
        &["Veh", "Drug"],
        &[
            ("D1", &[&[Some(10.0), Some(10.5), Some(9.7)], &[Some(14.0), Some(14.4), Some(13.8)]]),
            ("D2", &[&[Some(12.0), Some(12.4), Some(11.8)], &[Some(17.0), Some(17.6), Some(16.7)]]),
            ("D3", &[&[Some(15.0), Some(15.6), Some(14.7)], &[Some(22.0), Some(22.5), Some(21.6)]]),
        ],
    );
    let spec_2x3 = AnalysisSpec::new(
        "res-f41-2x3",
        "f41-2x3",
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            comparison_family_mode: curvebook_doc::FactorialComparisonFamilyMode::Standard,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::Scheffe, ..Default::default() },
            ..Default::default()
        }),
    )
    .expect("2x3 scheffe");
    ok_cmd(&mut session, "analysis.run", json!({ "spec": spec_2x3, "overwrite": true }));
    let txt_2x3 = generate_public_report(&mut session, "res-f41-2x3", "plain", "methods");
    let full_2x3 = generate_public_report(&mut session, "res-f41-2x3", "plain", "full");
    for (scope, rep) in [("methods", &txt_2x3), ("full", &full_2x3)] {
        let vs = curvebook_testkit::metamorphic::check_methods_report_honesty(rs(&session, "res-f41-2x3"), rep);
        assert!(vs.is_empty(), "F41b ({scope}) testkit violations: {vs:?}");
    }
    assert!(
        txt_2x3.contains("Scheff") && txt_2x3.contains("Sidak FWER correction was substituted"),
        "F41b mixed 2x3 design must disclose both Scheffe and Sidak substitution:\n{txt_2x3}"
    );

    // 3. F42: Dunnett -> Studentized Maximum Modulus (SMM) fallback prose disclosure.
    create_col_table_f64(
        &mut session,
        "f42-rm",
        "PairedRepeatedMeasures",
        &[
            ("Ctrl", &[10.0, 12.0, 9.0, 14.0, 11.0, 13.0]),
            ("Trt1", &[11.0, 15.0, 10.5, 16.0, 12.0, 14.5]),
            ("Trt2", &[14.0, 12.5, 16.0, 15.0, 18.5, 14.0]),
            ("Trt3", &[20.0, 18.0, 22.0, 19.5, 25.0, 21.0]),
        ],
    );
    let spec_smm = AnalysisSpec::new(
        "res-f42-smm",
        "f42-rm",
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::RepeatedMeasures { geisser_greenhouse: true },
            sphericity_correction: Some(RmSphericityCorrection::GreenhouseGeisser),
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::Dunnett { control_column: 0 }, ..Default::default() },
            ..Default::default()
        }),
    )
    .expect("rm dunnett");
    ok_cmd(&mut session, "analysis.run", json!({ "spec": spec_smm, "overwrite": true }));
    let mut doc_smm = session.document().clone();
    let rs_smm = doc_smm.result_sheet_mut(&SheetId::new("res-f42-smm")).expect("res-f42-smm");
    let mc_smm = rs_smm.tabs.iter_mut().find(|t| t.kind == ResultTabKind::MultipleComparisons).expect("mc tab");
    if !mc_smm.footnotes.iter().any(|f| f.contains("Studentized Maximum Modulus")) {
        mc_smm.footnotes.push(String::from(
            "Contrast correlation structure is non-estimable in single-factor Dunnett form; conservative Studentized Maximum Modulus adjustment applied.",
        ));
    }
    let smm_methods = generate_methods_report_with_scope(&doc_smm, &SheetId::new("res-f42-smm"), ReportFormat::PlainText, ReportScope::Methods)
        .expect("smm report");
    assert!(
        smm_methods.contains("Studentized Maximum Modulus (SMM) FWER adjustment"),
        "F42 must disclose SMM fallback instead of claiming exact Dunnett:\n{smm_methods}"
    );
    assert!(
        !smm_methods.contains("Dunnett's many-to-one comparison"),
        "F42 must not affirmatively claim exact Dunnett when SMM fallback ran:\n{smm_methods}"
    );

    // 3b. F70b: Welch Dunnett -> SMM fallback prose MUST include both "Dunnett" and "Studentized Maximum Modulus (SMM)".
    let spec_welch_smm = AnalysisSpec::new(
        "res-f70b-welch-smm",
        "f42-rm",
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::BrownForsytheAndWelch,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::Dunnett { control_column: 0 }, ..Default::default() },
            ..Default::default()
        }),
    )
    .expect("welch dunnett");
    ok_cmd(&mut session, "analysis.run", json!({ "spec": spec_welch_smm, "overwrite": true }));
    let mut doc_wsmm = session.document().clone();
    let rs_wsmm = doc_wsmm.result_sheet_mut(&SheetId::new("res-f70b-welch-smm")).expect("res-f70b-welch-smm");
    let mc_wsmm = rs_wsmm.tabs.iter_mut().find(|t| t.kind == ResultTabKind::MultipleComparisons).expect("welch mc tab");
    mc_wsmm.footnotes.push(String::from(
        "Contrast correlation structure is non-estimable in single-factor Dunnett form; conservative Studentized Maximum Modulus adjustment applied.",
    ));
    let wsmm_methods =
        generate_methods_report_with_scope(&doc_wsmm, &SheetId::new("res-f70b-welch-smm"), ReportFormat::PlainText, ReportScope::Methods)
            .expect("wsmm report");
    assert!(
        wsmm_methods.contains("Dunnett") && wsmm_methods.contains("Studentized Maximum Modulus (SMM)") && wsmm_methods.contains("falling back"),
        "F70b Welch Dunnett->SMM must mention both Dunnett and SMM fallback:\n{wsmm_methods}"
    );
    let wsmm_vs = curvebook_testkit::metamorphic::check_methods_report_honesty(
        doc_wsmm.result_sheet(&SheetId::new("res-f70b-welch-smm")).expect("rs"),
        &wsmm_methods,
    );
    assert!(wsmm_vs.is_empty(), "F70b Welch Dunnett->SMM oracle violations: {wsmm_vs:?}");

    // 4. F43: MV classical 3-way RM overrides max_interaction_order < 3 -> must state full 3-way model!
    let mut subj = Vec::new();
    let mut fa = Vec::new();
    let mut fb = Vec::new();
    let mut fc = Vec::new();
    let mut y = Vec::new();
    for s_idx in 0..4 {
        let s_name = format!("S{}", s_idx + 1);
        for (ai, a_lbl) in ["A1", "A2"].iter().enumerate() {
            for (bi, b_lbl) in ["B1", "B2"].iter().enumerate() {
                for (ci, c_lbl) in ["C1", "C2"].iter().enumerate() {
                    subj.push(json!(s_name));
                    fa.push(json!(a_lbl));
                    fb.push(json!(b_lbl));
                    fc.push(json!(c_lbl));
                    let jitter = ((s_idx * 7 + ai * 3 + bi * 5 + ci) % 5) as f64 * 0.23;
                    let val = 10.0
                        + (s_idx as f64) * 1.1
                        + (ai as f64) * 2.5
                        + (bi as f64) * 1.8
                        + (ci as f64) * 3.1
                        + ((ai * bi * ci) as f64) * 2.0
                        + jitter;
                    y.push(json!(val));
                }
            }
        }
    }
    create_mv_table(
        &mut session,
        "f43-mv",
        &[
            ("Subject", "Label", &subj),
            ("FactorA", "Categorical", &fa),
            ("FactorB", "Categorical", &fb),
            ("FactorC", "Categorical", &fc),
            ("Response", "Continuous", &y),
        ],
    );
    let spec_f43 = AnalysisSpec::new(
        "res-f43",
        "f43-mv",
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            three_way: true,
            multifactor_columns: vec![1, 2, 3],
            response_column: Some(4),
            three_way_rm_factors: Some([true, true, true]),
            max_interaction_order: 1,
            formula: None,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::None, ..Default::default() },
            ..Default::default()
        }),
    )
    .expect("f43 spec");
    ok_cmd(&mut session, "analysis.run", json!({ "spec": spec_f43, "overwrite": true }));
    check_existing_result_sheet(&mut session, "res-f43", "F43/mv_3way_rm_order_override", true, &mut findings);
    let txt_f43 = generate_public_report(&mut session, "res-f43", "plain", "methods");
    assert!(
        txt_f43.contains("full 3-way factorial model including the 3-way interaction") && txt_f43.contains("overridden"),
        "F43 must disclose full 3-way model override:\n{txt_f43}"
    );
    assert!(!txt_f43.contains("up to order-1 interactions"), "F43 must not claim reduced order-1 interactions:\n{txt_f43}");

    assert_no_honesty_findings("honest_groups_step5_f41_f42_f43", 2, &findings);
}

#[test]
fn honest_groups_step5_f46_f47_f52_f58a_scope_effect_sizes_run_blocked_and_cld_gating() {
    let mut session = Session::new();
    let mut findings = Vec::new();

    // 1. F46a: Pre-summarized 3-column OneSampleT with selected_data_sets = [] analyzes ONLY Column 1.
    let mut pre = ColumnTable::new_with_subcolumns(ColumnDesignHint::UnpairedReplicates, SubcolumnMode::MeanSdN, 3, 1).expect("presum table");
    pre.data_sets[0].title = String::from("AlphaOnly");
    pre.data_sets[1].title = String::from("UnusedBeta");
    pre.data_sets[2].title = String::from("UnusedGamma");
    for (c, (m, sd, n)) in [(12.0, 2.0, 8.0), (15.0, 3.0, 10.0), (20.0, 2.5, 9.0)].into_iter().enumerate() {
        pre.data_sets[c].cells[0] = vec![Cell::number(m), Cell::number(sd), Cell::number(n)];
    }
    let mut doc_f46 = ProjectDocument::new("F46 PreSum").expect("doc");
    doc_f46.add_data_sheet(DataSheet::new("ds-f46", "PreSum3", TableArchetype::Column(pre)).expect("ds")).expect("add ds");
    let spec_f46 = AnalysisSpec::new(
        "res-f46",
        "ds-f46",
        AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::OneSampleT { hypothetical: 10.0 }, ..Default::default() }),
    )
    .expect("f46 spec");
    let ds_f46 = doc_f46.data_sheet(&SheetId::new("ds-f46")).expect("ds");
    let rs_f46 = curvebook_stats::run_analysis(ds_f46, &spec_f46).expect("run f46");
    doc_f46.add_result_sheet(rs_f46).expect("add rs");
    let f46_methods =
        generate_methods_report_with_scope(&doc_f46, &SheetId::new("res-f46"), ReportFormat::PlainText, ReportScope::Methods).expect("m");
    let f46_full =
        generate_methods_report_with_scope(&doc_f46, &SheetId::new("res-f46"), ReportFormat::PlainText, ReportScope::FullReport).expect("f");
    assert!(
        f46_methods.contains("AlphaOnly (n = 8)") && !f46_methods.contains("UnusedBeta") && !f46_methods.contains("UnusedGamma"),
        "F46a methods:\n{f46_methods}"
    );
    assert!(
        f46_full.contains("Selected columns analyzed: AlphaOnly") && !f46_full.contains("All columns analyzed") && !f46_full.contains("UnusedBeta"),
        "F46a full:\n{f46_full}"
    );

    // 2. F46b + F47: Raw 3-column OneSampleT:
    //    (a) empty selected_data_sets executes on Column 0 only -> sample sizes & Study Context list only PrimaryCol;
    //    (b) explicit selected_data_sets = [0, 1, 2] executes multi-column family with TOST + JZS Bayes factor scoped to Column 1 (UpToDate + Dirty).
    create_col_table_f64(
        &mut session,
        "f47-1s",
        "UnpairedReplicates",
        &[
            ("PrimaryCol", &[10.1, 10.4, 9.8, 10.3, 10.0, 10.2]),
            ("SecondCol", &[14.0, 14.5, 13.8, 14.2, 14.1, 14.3]),
            ("ThirdCol", &[19.0, 19.6, 18.7, 19.3, 19.1, 19.4]),
        ],
    );
    let spec_f46_raw_single = AnalysisSpec::new(
        "res-f46-raw-single",
        "f47-1s",
        AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::OneSampleT { hypothetical: 10.0 }, ..Default::default() }),
    )
    .expect("f46 raw single");
    ok_cmd(&mut session, "analysis.run", json!({ "spec": spec_f46_raw_single, "overwrite": true }));
    let f46_raw_m = generate_public_report(&mut session, "res-f46-raw-single", "plain", "methods");
    let f46_raw_f = generate_public_report(&mut session, "res-f46-raw-single", "plain", "full");
    assert!(
        f46_raw_m.contains("PrimaryCol (n = 6)") && !f46_raw_m.contains("SecondCol") && !f46_raw_m.contains("ThirdCol"),
        "F46b raw single-col OneSampleT (empty selected_data_sets) must report PrimaryCol only:\n{f46_raw_m}"
    );
    assert!(
        f46_raw_f.contains("Selected columns analyzed: PrimaryCol") && !f46_raw_f.contains("All columns analyzed"),
        "F46b full report must report Selected columns analyzed: PrimaryCol:\n{f46_raw_f}"
    );

    let mut spec_f47 = AnalysisSpec::new(
        "res-f47",
        "f47-1s",
        AnalysisKind::TwoGroupComparison(TwoGroupSpec {
            method: TwoGroupMethod::OneSampleT { hypothetical: 10.0 },
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::HolmBonferroni, ..Default::default() },
            equivalence: Some(curvebook_doc::EquivalenceSpec {
                lower: -2.0,
                upper: 2.0,
                unit: curvebook_doc::EquivalenceBoundsUnit::Raw,
                reason: None,
            }),
            bayes_factor: Some(curvebook_doc::BayesFactorSpec::default()),
            ..Default::default()
        }),
    )
    .expect("f47 spec");
    spec_f47.selected_data_sets = vec![0, 1, 2];
    ok_cmd(&mut session, "analysis.run", json!({ "spec": spec_f47, "overwrite": true }));
    check_existing_result_sheet(&mut session, "res-f47", "F47/multi_1s_tost_bf_scope", true, &mut findings);
    let f47_methods = generate_public_report(&mut session, "res-f47", "plain", "methods");
    assert!(
        f47_methods.contains("Equivalence was evaluated on the primary column \"PrimaryCol\" only (1 of 3 analyzed columns)"),
        "F47 must disclose Column-1 TOST scope:\n{f47_methods}"
    );
    assert!(
        f47_methods.contains("was computed on the primary column \"PrimaryCol\" only (1 of 3 analyzed columns)"),
        "F47 must disclose Column-1 JZS Bayes factor scope:\n{f47_methods}"
    );

    // F46c: Mark res-f47 Dirty (with selected_data_sets = [0, 1, 2]) and verify family size 3 is still reported!
    let mut dirty_doc = session.document().clone();
    dirty_doc.result_sheet_mut(&SheetId::new("res-f47")).expect("res-f47").status = ResultStatus::Dirty;
    let dirty_methods =
        generate_methods_report_with_scope(&dirty_doc, &SheetId::new("res-f47"), ReportFormat::PlainText, ReportScope::Methods).expect("dirty");
    assert!(
        dirty_methods.contains("Across the family of 3 columns tested simultaneously"),
        "F46c Dirty multi-col OneSampleT must keep family size 3:\n{dirty_methods}"
    );

    // F47b: MixedExactAndAsymptotic OneSampleWilcoxon prose.
    let spec_w_mix = AnalysisSpec::new(
        "res-f47-wmix",
        "f47-1s",
        AnalysisKind::TwoGroupComparison(TwoGroupSpec {
            method: TwoGroupMethod::OneSampleWilcoxon { hypothetical: 10.0 },
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::HolmBonferroni, ..Default::default() },
            ..Default::default()
        }),
    )
    .expect("wmix spec");
    ok_cmd(&mut session, "analysis.run", json!({ "spec": spec_w_mix, "overwrite": true }));
    let mut mix_doc = session.document().clone();
    mix_doc.result_sheet_mut(&SheetId::new("res-f47-wmix")).expect("wmix").p_value_method = Some(RuntimePValueMethod::MixedExactAndAsymptotic);
    let mix_txt =
        generate_methods_report_with_scope(&mix_doc, &SheetId::new("res-f47-wmix"), ReportFormat::PlainText, ReportScope::Methods).expect("mix");
    assert!(
        mix_txt.contains("exact signed-rank P values for small untied columns and tie-/continuity-corrected asymptotic normal approximations"),
        "F47b must describe MixedExactAndAsymptotic honestly:\n{mix_txt}"
    );

    // 3. F52a: UnpairedT where Group A has SD = 0 (Glass's delta omitted) must not falsely claim Glass's delta was computed!
    create_col_table_f64(
        &mut session,
        "f52-glass",
        "UnpairedReplicates",
        &[("ConstA", &[10.0, 10.0, 10.0, 10.0, 10.0]), ("VaryB", &[12.0, 14.0, 13.5, 15.0, 12.5])],
    );
    run_and_check_case(
        &mut session,
        "res-f52-glass",
        json!({
            "source_sheet_id": "f52-glass",
            "kind": { "TwoGroupComparison": patched_default_json::<TwoGroupSpec>(json!({ "method": "UnpairedT", "compute_effect_sizes": true })) },
        }),
        "F52/glass_delta_zero_sd",
        false,
        true,
        &mut findings,
    );
    let glass_txt = generate_public_report(&mut session, "res-f52-glass", "plain", "methods");
    assert!(glass_txt.contains("Glass's delta was omitted"), "F52a must disclose omitted Glass's delta:\n{glass_txt}");

    // 4. F52b: Run-blocked OneWayAnova (GroupedTable) with LinearTrend discloses replicate averaging AND within-run contrasts.
    create_grouped_table(
        &mut session,
        "f52-rb",
        &["Run 1", "Run 2", "Run 3"],
        &[
            ("Ctrl", &[&[Some(10.0), Some(10.4)], &[Some(11.0), Some(11.2)], &[Some(9.8), Some(10.2)]]),
            ("Low", &[&[Some(12.0), Some(12.4)], &[Some(13.1), Some(13.3)], &[Some(11.9), Some(12.1)]]),
            ("High", &[&[Some(15.0), Some(15.5)], &[Some(16.2), Some(16.4)], &[Some(14.8), Some(15.2)]]),
        ],
    );
    let spec_rb_lt = AnalysisSpec::new(
        "res-f52-rb",
        "f52-rb",
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::RepeatedMeasures { geisser_greenhouse: false },
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::LinearTrend, ..Default::default() },
            ..Default::default()
        }),
    )
    .expect("rb lt");
    ok_cmd(&mut session, "analysis.run", json!({ "spec": spec_rb_lt, "overwrite": true }));
    check_existing_result_sheet(&mut session, "res-f52-rb", "F52/run_blocked_linear_trend", true, &mut findings);
    let rb_txt = generate_public_report(&mut session, "res-f52-rb", "plain", "methods");
    assert!(
        rb_txt.contains("Technical replicates within each run-condition cell were averaged")
            && rb_txt.contains("linear trend")
            && rb_txt.contains("Within-run contrasts compared each condition only with the reference condition"),
        "F52b must disclose replicate averaging, linear trend, and unadjusted within-run contrasts:\n{rb_txt}"
    );

    // 5. F52c: PValueStack unstarred FDR lead says FDR q-values / BKY decisions instead of "adjusted P values".
    create_col_table_f64(&mut session, "f52-ps", "UnpairedReplicates", &[("RawP", &[0.002, 0.015, 0.04, 0.35])]);
    for (res_id, method, expected) in [
        ("res-f52-ps-bh", PValueStackMethod::BenjaminiHochberg, "FDR q-values"),
        ("res-f52-ps-bky", PValueStackMethod::TwoStageBky, "FDR discovery decisions (two-stage BKY)"),
    ] {
        let spec_ps = AnalysisSpec::new(res_id, "f52-ps", AnalysisKind::PValueStack(PValueStackSpec { method, threshold: 0.05, column: Some(0) }))
            .expect("ps spec");
        ok_cmd(&mut session, "analysis.run", json!({ "spec": spec_ps, "overwrite": true }));
        let ps_methods = generate_public_report(&mut session, res_id, "plain", "methods");
        let ps_full = generate_public_report(&mut session, res_id, "plain", "full");
        for (scope, txt) in [("methods", ps_methods.as_str()), ("full", ps_full.split("Stored Results Summary").next().unwrap_or(ps_full.as_str()))] {
            assert!(txt.contains(expected), "F52c ({res_id}/{scope}) expected `{expected}`:\n{txt}");
            assert!(!txt.contains("reporting adjusted P values"), "F52c ({res_id}/{scope}) must not say `reporting adjusted P values`:\n{txt}");
        }
    }

    // 6. F58a: CLD prose gating — skipped figures (Dunnett, Stacked grouped, non-categorical Xy) MUST omit CLD prose,
    //    while valid Column Tukey CLD figure MUST emit CLD prose!
    create_col_table_f64(
        &mut session,
        "f58-col",
        "UnpairedReplicates",
        &[("A", &[10.0, 11.0, 10.5, 11.2]), ("B", &[14.0, 15.0, 14.5, 15.2]), ("C", &[22.0, 23.0, 22.5, 23.2])],
    );
    let spec_dun = AnalysisSpec::new(
        "res-f58-dun",
        "f58-col",
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::OrdinaryAnova,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::Dunnett { control_column: 0 }, ..Default::default() },
            ..Default::default()
        }),
    )
    .expect("dunnett");
    let spec_tuk = AnalysisSpec::new(
        "res-f58-tuk",
        "f58-col",
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::OrdinaryAnova,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::TukeyHsd, ..Default::default() },
            ..Default::default()
        }),
    )
    .expect("tukey");
    ok_cmd(&mut session, "analysis.run", json!({ "spec": spec_dun, "overwrite": true }));
    ok_cmd(&mut session, "analysis.run", json!({ "spec": spec_tuk, "overwrite": true }));
    let mut doc_cld = session.document().clone();
    let ds_col = doc_cld.data_sheet(&SheetId::new("f58-col")).expect("f58-col").clone();
    // (a) Dunnett CLD -> skipped (incomplete pairwise graph) -> NO CLD prose!
    let mut g_dun = GraphSheet::new_uninitialized_for_data(SheetId::new("g-f58-dun"), &ds_col).expect("g-dun");
    g_dun.title = String::from("Dunnett Skipped");
    g_dun.spec.pairwise_display_mode = PairwiseDisplayMode::CompactLetterDisplayOnly;
    g_dun.spec.compact_letter_display = Some(curvebook_doc::CompactLetterDisplaySpec::new("res-f58-dun"));
    doc_cld.add_graph_sheet(g_dun).expect("add g_dun");
    // (b) Valid Tukey CLD -> drawn -> MUST emit CLD prose!
    let mut g_tuk = GraphSheet::new_uninitialized_for_data(SheetId::new("g-f58-tuk"), &ds_col).expect("g-tuk");
    g_tuk.title = String::from("Tukey Valid");
    g_tuk.spec.pairwise_display_mode = PairwiseDisplayMode::CompactLetterDisplayOnly;
    g_tuk.spec.compact_letter_display = Some(curvebook_doc::CompactLetterDisplaySpec::new("res-f58-tuk"));
    doc_cld.add_graph_sheet(g_tuk).expect("add g_tuk");
    // (c) Stacked Grouped bar chart linked to Factorial Tukey -> stacked_cld_guarded -> NO CLD prose!
    create_grouped_table(
        &mut session,
        "f58-grp",
        &["R1", "R2"],
        &[("C1", &[&[Some(10.0), Some(11.0)], &[Some(14.0), Some(15.0)]]), ("C2", &[&[Some(12.0), Some(13.0)], &[Some(20.0), Some(21.0)]])],
    );
    let spec_fac_tuk = AnalysisSpec::new(
        "res-f58-fac",
        "f58-grp",
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            comparison_family_mode: curvebook_doc::FactorialComparisonFamilyMode::SingleGrandFamily,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::TukeyHsd, ..Default::default() },
            ..Default::default()
        }),
    )
    .expect("fac tuk");
    ok_cmd(&mut session, "analysis.run", json!({ "spec": spec_fac_tuk, "overwrite": true }));
    let mut doc_stack = session.document().clone();
    let ds_grp = doc_stack.data_sheet(&SheetId::new("f58-grp")).expect("f58-grp").clone();
    let mut g_stack = GraphSheet::new_uninitialized_for_data(SheetId::new("g-f58-stack"), &ds_grp).expect("g-stack");
    g_stack.title = String::from("Stacked Guarded");
    g_stack.spec.kind = GraphKind::Grouped;
    g_stack.spec.grouped_arrangement = GroupedArrangement::Stacked;
    g_stack.spec.pairwise_display_mode = PairwiseDisplayMode::CompactLetterDisplayOnly;
    g_stack.spec.compact_letter_display = Some(curvebook_doc::CompactLetterDisplaySpec::new("res-f58-fac"));
    doc_stack.add_graph_sheet(g_stack).expect("add g_stack");

    let rep_dun =
        generate_methods_report_with_scope(&doc_cld, &SheetId::new("res-f58-dun"), ReportFormat::PlainText, ReportScope::Methods).expect("dun");
    let rep_tuk =
        generate_methods_report_with_scope(&doc_cld, &SheetId::new("res-f58-tuk"), ReportFormat::PlainText, ReportScope::Methods).expect("tuk");
    let rep_stack =
        generate_methods_report_with_scope(&doc_stack, &SheetId::new("res-f58-fac"), ReportFormat::PlainText, ReportScope::Methods).expect("stack");
    assert!(!rep_dun.contains("Compact letter display"), "F58a: Dunnett skipped CLD must omit CLD prose:\n{rep_dun}");
    assert!(rep_tuk.contains("Compact letter display (figure \"Tukey Valid\")"), "F58a: valid Tukey CLD must emit CLD prose:\n{rep_tuk}");
    assert!(!rep_stack.contains("Compact letter display"), "F58a: Stacked guarded CLD must omit CLD prose:\n{rep_stack}");

    assert_no_honesty_findings("honest_groups_step5_f46_f47_f52_f58a", 3, &findings);
}

#[test]
fn honest_groups_step5_round2_f66_f67_f75b_f77b_f80b_f80f() {
    let mut session = Session::new();
    let mut findings = Vec::new();

    // 1. F66: 3-way GroupedTable with three_way_rm_factors: Some([true, false, false]) & repeated_measures: None.
    //    (a) mixed_effects_reml: true, ss_type: TypeI, compute_effect_sizes: true -> REML + Type III + omitted effect sizes!
    //    (b) mixed_effects_reml: false, sphericity_correction: GG, max_interaction_order: 1 -> classical 3-way RM + override disclosure!
    create_grouped_table(
        &mut session,
        "f66-3way",
        &["T1", "T2"],
        &[
            ("A1_B1", &[&[Some(10.0), Some(11.4), Some(12.2)], &[Some(12.1), Some(13.5), Some(14.4)]]),
            ("A1_B2", &[&[Some(11.2), Some(12.6), Some(13.1)], &[Some(13.6), Some(15.0), Some(15.9)]]),
            ("A2_B1", &[&[Some(14.0), Some(15.3), Some(16.0)], &[Some(17.2), Some(18.6), Some(19.4)]]),
            ("A2_B2", &[&[Some(15.8), Some(17.1), Some(18.2)], &[Some(20.1), Some(21.5), Some(22.6)]]),
        ],
    );
    let spec_f66_reml = AnalysisSpec::new(
        "res-f66-reml",
        "f66-3way",
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            three_way: true,
            repeated_measures: RepeatedMeasuresDesign::None,
            three_way_rm_factors: Some([true, false, false]),
            mixed_effects_reml: true,
            ss_type: SumOfSquaresType::TypeI,
            compute_effect_sizes: true,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::None, ..Default::default() },
            ..Default::default()
        }),
    )
    .expect("f66 reml");
    ok_cmd(&mut session, "analysis.run", json!({ "spec": spec_f66_reml, "overwrite": true }));
    check_existing_result_sheet(&mut session, "res-f66-reml", "F66/3way_rm_flags_reml", true, &mut findings);
    let f66_reml_txt = generate_public_report(&mut session, "res-f66-reml", "plain", "methods");
    assert!(
        f66_reml_txt.contains("repeated measures on the specified within-subject factor(s)")
            && f66_reml_txt.contains("Type III (partial / marginal)")
            && f66_reml_txt.contains("restricted maximum likelihood (REML)")
            && f66_reml_txt.contains("Effect sizes are not reported for REML mixed-effects fits"),
        "F66a must report RM REML + Type III + omitted effect sizes:\n{f66_reml_txt}"
    );
    assert!(
        !f66_reml_txt.contains("all factors between-subjects")
            && !f66_reml_txt.contains("Type I (sequential)")
            && !f66_reml_txt.contains("Partial eta-squared and eta-squared effect sizes were calculated"),
        "F66a must NOT claim between-subjects OLS, Type I SS, or calculated eta-squared:\n{f66_reml_txt}"
    );

    let spec_f66_ols = AnalysisSpec::new(
        "res-f66-ols",
        "f66-3way",
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            three_way: true,
            repeated_measures: RepeatedMeasuresDesign::None,
            three_way_rm_factors: Some([true, false, false]),
            mixed_effects_reml: false,
            sphericity_correction: RmSphericityCorrection::GreenhouseGeisser,
            max_interaction_order: 1,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::None, ..Default::default() },
            ..Default::default()
        }),
    )
    .expect("f66 ols");
    ok_cmd(&mut session, "analysis.run", json!({ "spec": spec_f66_ols, "overwrite": true }));
    check_existing_result_sheet(&mut session, "res-f66-ols", "F66/3way_rm_flags_classical", true, &mut findings);
    let f66_ols_txt = generate_public_report(&mut session, "res-f66-ols", "plain", "methods");
    assert!(
        f66_ols_txt.contains("repeated measures on the specified within-subject factor(s)")
            && f66_ols_txt.contains("classical balanced repeated-measures ANOVA")
            && f66_ols_txt.contains("Greenhouse-Geisser")
            && f66_ols_txt.contains("full 3-way factorial model")
            && !f66_ols_txt.contains("all factors between-subjects"),
        "F66b must report classical balanced 3-way RM + GG sphericity + full-model override:\n{f66_ols_txt}"
    );

    // 2. F67: FactorialAnova untargeted TwoFactorFamilies must describe pooled simple-effect families per varying factor (NOT marginal families).
    let spec_f67 = AnalysisSpec::new(
        "res-f67-tff",
        "f66-3way",
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            three_way: true,
            comparison_family_mode: curvebook_doc::FactorialComparisonFamilyMode::TwoFactorFamilies,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::TukeyHsd, ..Default::default() },
            ..Default::default()
        }),
    )
    .expect("f67 spec");
    ok_cmd(&mut session, "analysis.run", json!({ "spec": spec_f67, "overwrite": true }));
    check_existing_result_sheet(&mut session, "res-f67-tff", "F67/untargeted_two_factor_families", true, &mut findings);
    let f67_txt = generate_public_report(&mut session, "res-f67-tff", "plain", "methods");
    assert!(
        f67_txt.contains("pooled simple-effect within-level comparisons into one family per varying factor (no marginal-mean contrasts)"),
        "F67 must describe per-factor pooled simple-effect families:\n{f67_txt}"
    );
    assert!(!f67_txt.contains("two-factor marginal families"), "F67 must NOT claim two-factor marginal families:\n{f67_txt}");

    // 3. F75b: Contingency 3x2 table with all-zero 3rd row reduced to 2x2 -> accounting reports reduced 2 x 2 active cells!
    create_contingency_table(&mut session, "f75b-cont", &["Row1", "Row2", "EmptyRow"], &["Yes", "No"], &[&[12.0, 5.0], &[4.0, 15.0], &[0.0, 0.0]]);
    let spec_f75b = AnalysisSpec::new(
        "res-f75b",
        "f75b-cont",
        AnalysisKind::Contingency(ContingencySpec { method: ContingencyMethod::PearsonChiSquare { yates_continuity: true }, ..Default::default() }),
    )
    .expect("f75b spec");
    ok_cmd(&mut session, "analysis.run", json!({ "spec": spec_f75b, "overwrite": true }));
    let f75b_txt = generate_public_report(&mut session, "res-f75b", "plain", "methods");
    assert!(
        f75b_txt.contains("3 x 2 raw cells, reduced to 2 x 2 active non-empty cells after dropping all-zero margins"),
        "F75b UpToDate must disclose empty-margin reduction:\n{f75b_txt}"
    );
    let mut dirty_f75b = session.document().clone();
    dirty_f75b.result_sheet_mut(&SheetId::new("res-f75b")).expect("res-f75b").status = ResultStatus::Dirty;
    let f75b_dirty_txt = generate_methods_report_with_scope(&dirty_f75b, &SheetId::new("res-f75b"), ReportFormat::PlainText, ReportScope::Methods)
        .expect("f75b dirty");
    assert!(
        f75b_dirty_txt.contains("3 x 2 raw cells, reduced to 2 x 2 active non-empty cells after dropping all-zero margins"),
        "F75b Dirty must disclose empty-margin reduction:\n{f75b_dirty_txt}"
    );

    // 4. F77b: Subset-column accounting & Study Context must list ONLY analyzed columns (never "All columns analyzed" on 4-col tables!).
    create_col_table_f64(
        &mut session,
        "f77b-col4",
        "UnpairedReplicates",
        &[
            ("ColA", &[0.01, 0.04, 0.12, 0.25, 0.35, 0.45]),
            ("ColB", &[0.42, 0.55, 0.63, 0.72, 0.81, 0.91]),
            ("UnusedC", &[0.002, 0.015, 0.04, 0.20, 0.50, 0.80]),
            ("UnusedD", &[50.0, 52.0, 54.0, 56.0, 58.0, 60.0]),
        ],
    );
    let f77b_cases: Vec<(&str, AnalysisKind, &str, &[&str])> = vec![
        (
            "res-f77b-tg",
            AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::UnpairedT, ..Default::default() }),
            "Selected columns analyzed: ColA, ColB",
            &["UnusedC", "UnusedD"],
        ),
        ("res-f77b-roc", AnalysisKind::RocCurve(RocSpec::default()), "Selected columns analyzed: ColA, ColB", &["UnusedC", "UnusedD"]),
        (
            "res-f77b-ba",
            AnalysisKind::BlandAltman(BlandAltmanSpec { column_a: 1, column_b: 3, percent_difference: false, xy_compare_x_vs_y: None }),
            "Selected columns analyzed: ColB, UnusedD",
            &["ColA", "UnusedC"],
        ),
        (
            "res-f77b-ps",
            AnalysisKind::PValueStack(PValueStackSpec { method: PValueStackMethod::BenjaminiHochberg, threshold: 0.05, column: Some(2) }),
            "Selected columns analyzed: UnusedC",
            &["ColA", "ColB", "UnusedD"],
        ),
    ];
    for (rid, kind, expected_ctx, forbidden) in f77b_cases {
        let spec = AnalysisSpec::new(rid, "f77b-col4", kind).expect("f77b spec");
        ok_cmd(&mut session, "analysis.run", json!({ "spec": spec, "overwrite": true }));
        let full = generate_public_report(&mut session, rid, "plain", "full");
        let methods = generate_public_report(&mut session, rid, "plain", "methods");
        assert!(full.contains(expected_ctx) && !full.contains("All columns analyzed"), "F77b ({rid}) full:\n{full}");
        for bad in forbidden {
            assert!(!methods.contains(bad), "F77b ({rid}) methods must not list unanalyzed column `{bad}`:\n{methods}");
        }
    }
    // MultipleRowTTests on a 4-column GroupedTable with empty selected_data_sets analyzes only columns 0 & 1!
    create_grouped_table(
        &mut session,
        "f77b-mr4",
        &["R1", "R2"],
        &[
            ("GrpA", &[&[Some(1.0), Some(1.4)], &[Some(2.0), Some(2.4)]]),
            ("GrpB", &[&[Some(3.0), Some(3.5)], &[Some(5.0), Some(5.4)]]),
            ("UnusedGrpC", &[&[Some(9.0), Some(9.2)], &[Some(8.0), Some(8.2)]]),
            ("UnusedGrpD", &[&[Some(20.0), Some(20.5)], &[Some(21.0), Some(21.5)]]),
        ],
    );
    let spec_f77b_mr =
        AnalysisSpec::new("res-f77b-mr", "f77b-mr4", AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec::default())).expect("f77b mr");
    ok_cmd(&mut session, "analysis.run", json!({ "spec": spec_f77b_mr, "overwrite": true }));
    let mr4_full = generate_public_report(&mut session, "res-f77b-mr", "plain", "full");
    let mr4_methods = generate_public_report(&mut session, "res-f77b-mr", "plain", "methods");
    assert!(
        mr4_full.contains("Selected columns analyzed: GrpA, GrpB") && !mr4_full.contains("All columns analyzed"),
        "F77b MultipleRowTTests full:\n{mr4_full}"
    );
    assert!(
        !mr4_methods.contains("UnusedGrpC") && !mr4_methods.contains("UnusedGrpD"),
        "F77b MultipleRowTTests methods must omit unanalyzed columns:\n{mr4_methods}"
    );

    // 5. F80b: PValueStack TwoStageBky with stars=true must NOT call BKY decision values "FDR q-values" or print "q <= 0.05".
    let mut spec_f80b = AnalysisSpec::new(
        "res-f80b-bky",
        "f77b-col4",
        AnalysisKind::PValueStack(PValueStackSpec { method: PValueStackMethod::TwoStageBky, threshold: 0.05, column: Some(2) }),
    )
    .expect("f80b spec");
    spec_f80b.show_significance_stars = true;
    ok_cmd(&mut session, "analysis.run", json!({ "spec": spec_f80b, "overwrite": true }));
    let bky_methods = generate_public_report(&mut session, "res-f80b-bky", "plain", "methods");
    let bky_full = generate_public_report(&mut session, "res-f80b-bky", "plain", "full");
    assert!(
        bky_methods.contains("Threshold-dependent two-stage BKY discovery decision values (not threshold-independent FDR q-values)"),
        "F80b methods:\n{bky_methods}"
    );
    assert!(
        bky_full.contains("decision value <= 0.05")
            && !bky_full.contains("for q <= 0.05")
            && !bky_full.contains("Adjusted P values (or FDR q-values)"),
        "F80b full star legend must use `decision value` instead of `q`:\n{bky_full}"
    );

    // 6. F80f: Run-blocked RM ANOVA with report_confidence_intervals: false still emits simultaneous CIs -> prose must disclose them!
    create_grouped_table(
        &mut session,
        "f80f-rb",
        &["Run1", "Run2", "Run3", "Run4"],
        &[
            ("Ctrl", &[&[Some(10.0), Some(10.4)], &[Some(11.0), Some(11.5)], &[Some(9.5), Some(9.9)], &[Some(12.0), Some(12.4)]]),
            ("DrugA", &[&[Some(14.0), Some(14.5)], &[Some(15.2), Some(15.7)], &[Some(13.6), Some(14.1)], &[Some(16.0), Some(16.5)]]),
            ("DrugB", &[&[Some(19.0), Some(19.6)], &[Some(20.1), Some(20.8)], &[Some(18.5), Some(19.0)], &[Some(21.0), Some(21.4)]]),
        ],
    );
    let spec_f80f = AnalysisSpec::new(
        "res-f80f-rb",
        "f80f-rb",
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::RepeatedMeasures { geisser_greenhouse: true },
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::TukeyHsd, report_confidence_intervals: false, ..Default::default() },
            ..Default::default()
        }),
    )
    .expect("f80f spec");
    ok_cmd(&mut session, "analysis.run", json!({ "spec": spec_f80f, "overwrite": true }));
    let rb_tab = rs(&session, "res-f80f-rb").tabs.iter().find(|t| t.id == "run-blocked-contrasts").expect("run-blocked tab");
    assert!(
        rb_tab.column_headers.iter().any(|h| h.contains("CI (simultaneous)")),
        "F80f fixture must emit simultaneous CIs, got {:?}",
        rb_tab.column_headers
    );
    let f80f_txt = generate_public_report(&mut session, "res-f80f-rb", "plain", "methods");
    assert!(
        f80f_txt.contains("with multiplicity-adjusted confidence intervals"),
        "F80f must disclose emitted simultaneous CIs even when report_confidence_intervals=false:\n{f80f_txt}"
    );

    assert_no_honesty_findings("honest_groups_step5_round2_f66_f67_f75b_f77b_f80b_f80f", 3, &findings);
}

#[test]
fn honest_groups_step5_f81_column_table_multiple_row_t_tests_all_columns() {
    let mut session = Session::new();
    let mut findings = Vec::new();

    // F81: On a ColumnTable, MultipleRowTTests splits ALL columns (0..N/2 vs N/2..N), NOT just columns 0..2!
    create_col_table_f64(
        &mut session,
        "f81-col4",
        "UnpairedReplicates",
        &[("A1", &[10.0, 11.0, 9.5]), ("A2", &[10.4, 11.3, 9.8]), ("B1", &[14.0, 15.2, 13.8]), ("B2", &[14.6, 15.8, 14.1])],
    );
    let spec_f81 =
        AnalysisSpec::new("res-f81-mr-col", "f81-col4", AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec::default())).expect("f81 spec");
    ok_cmd(&mut session, "analysis.run", json!({ "spec": spec_f81, "overwrite": true }));
    check_existing_result_sheet(&mut session, "res-f81-mr-col", "F81/column_table_mr_all_cols", true, &mut findings);
    let full = generate_public_report(&mut session, "res-f81-mr-col", "plain", "full");
    let methods = generate_public_report(&mut session, "res-f81-mr-col", "plain", "methods");
    assert!(
        full.contains("All columns analyzed: A1, A2, B1, B2"),
        "F81: Study Context must list all 4 ColumnTable columns (Group A + Group B):\n{full}"
    );
    for col in ["A1 (n = 3)", "A2 (n = 3)", "B1 (n = 3)", "B2 (n = 3)"] {
        assert!(methods.contains(col), "F81: Manuscript sample sizes must include `{col}`:\n{methods}");
    }

    // F81b: XyTable GLM analyzes only the resolved response Y series (matching scope.rs), NOT unanalyzed Y series!
    let mut xy = curvebook_doc::XyTable::new(SubcolumnMode::Single, 2, 8).expect("xy table");
    xy.x_title = String::from("Dose");
    xy.data_sets[0].title = String::from("RespA");
    xy.data_sets[1].title = String::from("RespB");
    for r in 0..8 {
        let x = (r + 1) as f64;
        xy.x_cells[r][0] = Cell::number(x);
        xy.data_sets[0].cells[r][0] = Cell::number(2.0 + 1.5 * x + (r % 3) as f64 * 0.2);
        xy.data_sets[1].cells[r][0] = Cell::number(50.0 - 0.5 * x);
    }
    let mut doc_xy = ProjectDocument::new("F81b Xy GLM").expect("doc");
    doc_xy.add_data_sheet(DataSheet::new(SheetId::new("f81-xy-glm"), "f81-xy-glm", TableArchetype::Xy(xy)).expect("xy ds")).expect("add xy ds");
    let mut sess_xy = Session::from_document(doc_xy);
    let spec_xy_glm = AnalysisSpec::new(
        "res-f81-xy-glm",
        "f81-xy-glm",
        AnalysisKind::GeneralizedLinearModel(curvebook_doc::GlmSpec {
            family: curvebook_doc::GlmFamily::Linear,
            response_column: 0,
            predictor_columns: vec![0],
            ..Default::default()
        }),
    )
    .expect("xy glm spec");
    ok_cmd(&mut sess_xy, "analysis.run", json!({ "spec": spec_xy_glm, "overwrite": true }));
    let glm_full = generate_public_report(&mut sess_xy, "res-f81-xy-glm", "plain", "full");
    let glm_methods = generate_public_report(&mut sess_xy, "res-f81-xy-glm", "plain", "methods");
    assert!(
        glm_full.contains("Selected columns analyzed: RespA") && !glm_full.contains("All columns analyzed") && !glm_full.contains("RespB"),
        "F81b: XyTable GLM Study Context must list only RespA (not RespB):\n{glm_full}"
    );
    assert!(
        glm_methods.contains("RespA (n = 8)") && !glm_methods.contains("RespB"),
        "F81b: XyTable GLM Manuscript sample sizes must list only RespA (not RespB):\n{glm_methods}"
    );

    assert_no_honesty_findings("honest_groups_step5_f81", 1, &findings);
}
