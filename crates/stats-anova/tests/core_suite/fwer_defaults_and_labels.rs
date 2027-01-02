//! Earned tests for R33.11: family-wise follow-up defaults (`SP8.4`, `SPD15`)
//! and interval/family labels (`SP8.6`, `SPD17`).

use curvebook_doc::{
    AnalysisKind, Cell, FactorialAnovaSpec, FactorialComparisonFamilyMode, IntervalCoverage, MultipleRowTestsSpec, MultiplicityMethod,
    MultiplicitySpec, OneWayAnovaSpec, OneWayMethod, PValueStackSpec, ResultSheet, VariableRole,
};
use curvebook_stats_anova::{factorial_family_mode_is_supported, run_one_way_anova};
use curvebook_stats_core::StatsError;

use crate::common::{assert_all_sheet_numbers_finite, assert_close, col_sheet, mv_cells_sheet, run_kind, scalar, scalar_opt, tab_by_id};

#[test]
fn sp8_4_follow_up_defaults_by_variance_model_and_question() {
    // Default OneWayAnovaSpec pairs Welch's ANOVA with Games-Howell all-pairs FWER control.
    let def = OneWayAnovaSpec::default();
    assert_eq!(def.method, OneWayMethod::WelchAnova);
    assert_eq!(def.multiplicity.method, MultiplicityMethod::GamesHowell);
    assert_eq!(def.multiplicity.control_column, None);

    // Welch family: Games-Howell all-pairs, Holm-adjusted Welch vs. control.
    for method in [OneWayMethod::WelchAnova, OneWayMethod::LognormalWelch, OneWayMethod::BrownForsytheAndWelch, OneWayMethod::LognormalWelchBf] {
        assert!(method.uses_welch_unequal_variances());
        assert_eq!(method.default_all_pairs_multiplicity(), MultiplicityMethod::GamesHowell);
        let vs_ctrl = method.default_vs_control_multiplicity(1);
        assert_eq!(vs_ctrl.method, MultiplicityMethod::HolmBonferroni);
        assert_eq!(vs_ctrl.control_column, Some(1));
    }

    // Equal-variance family: Tukey-Kramer all-pairs, Dunnett vs. control.
    for method in [OneWayMethod::OrdinaryAnova, OneWayMethod::LognormalOrdinary] {
        assert!(!method.uses_welch_unequal_variances());
        assert_eq!(method.default_all_pairs_multiplicity(), MultiplicityMethod::TukeyHsd);
        let vs_ctrl = method.default_vs_control_multiplicity(0);
        assert_eq!(vs_ctrl.method, MultiplicityMethod::Dunnett { control_column: 0 });
        assert_eq!(vs_ctrl.control_column, None);
    }

    // Screening / P-value stacks retain FDR defaults.
    let mr = MultipleRowTestsSpec::default();
    assert_eq!(mr.multiplicity.method, MultiplicityMethod::BenjaminiHochbergFdr);
    assert!(mr.multiplicity.method.is_fdr());
    assert!(PValueStackSpec::default().method.is_fdr());
}

#[test]
fn sp8_6_simultaneous_marginal_fdr_and_unadjusted_labels_and_full_reporting() {
    // Four groups: A & B nearly identical (non-significant), C & D shifted (significant).
    let sheet = col_sheet(
        "sp86-col",
        &[
            ("Ctrl", &[10.0, 10.2, 9.8, 10.1, 9.9]),
            ("Low", &[10.1, 10.3, 9.9, 10.0, 10.2]),
            ("Mid", &[14.0, 14.5, 13.8, 14.2, 14.1]),
            ("High", &[20.0, 22.0, 18.5, 21.5, 19.0]),
        ],
    );

    // 1. Default Welch + Games-Howell: simultaneous CIs, Adjusted P, all m = 6 pairs reported.
    let gh = run_kind(&sheet, AnalysisKind::OneWayAnova(OneWayAnovaSpec::default())).unwrap();
    let gh_tab = tab_by_id(&gh, "multiple-comparisons");
    assert_eq!(gh_tab.rows.len(), 6, "all 6 comparisons including non-significant ones must be reported");
    assert!(gh_tab.column_headers.iter().any(|h| h == "Adjusted P"), "headers={:?}", gh_tab.column_headers);
    assert!(gh_tab.column_headers.iter().any(|h| h == "95% Simultaneous CI of Diff."), "headers={:?}", gh_tab.column_headers);
    let gh_notes = gh_tab.footnotes.join(" ");
    assert!(gh_notes.contains("all pairwise comparisons (m = 6); all 6 comparisons reported"), "notes={gh_notes}");
    assert!(gh_notes.contains("Games-Howell") && gh_notes.contains("FWER"), "notes={gh_notes}");
    assert!(gh_notes.contains("Intervals are simultaneous (family-wide 95% coverage)"), "notes={gh_notes}");

    // 2. Welch + Holm vs. control: Adjusted P, treatment vs. control (m = 3), omitted simultaneous CIs note.
    let holm_spec = OneWayAnovaSpec {
        method: OneWayMethod::WelchAnova,
        multiplicity: OneWayMethod::WelchAnova.default_vs_control_multiplicity(0),
        ..OneWayAnovaSpec::default()
    };
    let holm = run_kind(&sheet, AnalysisKind::OneWayAnova(holm_spec)).unwrap();
    let holm_tab = tab_by_id(&holm, "multiple-comparisons");
    assert_eq!(holm_tab.rows.len(), 3);
    assert!(holm_tab.column_headers.iter().any(|h| h == "Adjusted P"));
    let holm_notes = holm_tab.footnotes.join(" ");
    assert!(holm_notes.contains("treatment vs. control (m = 3)"), "notes={holm_notes}");
    assert!(holm_notes.contains("Holm-Bonferroni") && holm_notes.contains("FWER"), "notes={holm_notes}");
    assert!(holm_notes.contains("adjusting P values alone does not adjust confidence intervals"), "notes={holm_notes}");

    // 3. Unadjusted Fisher's LSD: Unadjusted P, Marginal CI, and expected false positives m * alpha = 0.30.
    let lsd_spec = OneWayAnovaSpec {
        method: OneWayMethod::OrdinaryAnova,
        multiplicity: MultiplicitySpec { method: MultiplicityMethod::FisherLsd, ..MultiplicitySpec::default() },
        ..OneWayAnovaSpec::for_method(OneWayMethod::OrdinaryAnova)
    };
    let lsd = run_kind(&sheet, AnalysisKind::OneWayAnova(lsd_spec)).unwrap();
    let lsd_tab = tab_by_id(&lsd, "multiple-comparisons");
    assert_eq!(lsd_tab.rows.len(), 6);
    assert!(lsd_tab.column_headers.iter().any(|h| h == "Unadjusted P"), "headers={:?}", lsd_tab.column_headers);
    assert!(lsd_tab.column_headers.iter().any(|h| h == "95% Marginal CI of Diff."), "headers={:?}", lsd_tab.column_headers);
    let lsd_notes = lsd_tab.footnotes.join(" ");
    assert!(lsd_notes.contains("Intervals are marginal (single-contrast 95% coverage"), "notes={lsd_notes}");
    assert!(lsd_notes.contains("Expected false positives under the universal null: m * alpha = 6 * 0.0500 = 0.30"), "notes={lsd_notes}");

    // 4. FDR (Benjamini-Hochberg): column header explicitly labelled "FDR q value".
    let fdr_spec = OneWayAnovaSpec { method: OneWayMethod::WelchAnova, multiplicity: MultiplicitySpec::fdr_default(), ..OneWayAnovaSpec::default() };
    let fdr = run_kind(&sheet, AnalysisKind::OneWayAnova(fdr_spec)).unwrap();
    let fdr_tab = tab_by_id(&fdr, "multiple-comparisons");
    assert!(fdr_tab.column_headers.iter().any(|h| h == "FDR q value"), "headers={:?}", fdr_tab.column_headers);
    let fdr_notes = fdr_tab.footnotes.join(" ");
    assert!(fdr_notes.contains("FDR q values reported"), "notes={fdr_notes}");

    // 5. Lognormal Welch + Games-Howell preserves "Simultaneous" on back-transformed ratio CIs.
    let ln_spec = OneWayAnovaSpec::for_method(OneWayMethod::LognormalWelch);
    let ln_analysis = curvebook_doc::AnalysisSpec::new("res-ln", "sp86-col", AnalysisKind::OneWayAnova(ln_spec.clone())).unwrap();
    let ln_res = run_one_way_anova(&sheet, &ln_analysis, &ln_spec).unwrap();
    let ln_tab = tab_by_id(&ln_res, "multiple-comparisons");
    assert!(ln_tab.column_headers.iter().any(|h| h == "95% Simultaneous CI of Log Diff."), "headers={:?}", ln_tab.column_headers);
    assert!(ln_tab.column_headers.iter().any(|h| h == "95% Simultaneous CI of Ratio"), "headers={:?}", ln_tab.column_headers);

    // IntervalCoverage classification sanity.
    assert_eq!(MultiplicityMethod::GamesHowell.interval_coverage(), IntervalCoverage::Simultaneous);
    assert_eq!(MultiplicityMethod::TukeyHsd.interval_coverage(), IntervalCoverage::Simultaneous);
    assert_eq!(MultiplicityMethod::FisherLsd.interval_coverage(), IntervalCoverage::Marginal);
    assert_eq!(MultiplicityMethod::HolmBonferroni.interval_coverage(), IntervalCoverage::Omitted);
}

#[test]
fn welch_games_howell_fallback_rejects_control_column_and_selected_pairs() {
    use curvebook_stats_core::error::StatsError;

    let sheet = col_sheet(
        "welch-fallback-family",
        &[("Ctrl", &[10.0, 10.5, 9.8, 10.2, 10.1]), ("Low", &[12.0, 12.6, 11.7, 12.3, 12.1]), ("High", &[16.0, 17.2, 15.4, 16.5, 16.1])],
    );
    for anova_method in [OneWayMethod::WelchAnova, OneWayMethod::BrownForsytheAndWelch] {
        for mult_method in [MultiplicityMethod::TukeyHsd, MultiplicityMethod::NewmanKeuls, MultiplicityMethod::Duncan] {
            let with_ctrl = OneWayAnovaSpec {
                method: anova_method,
                multiplicity: MultiplicitySpec { method: mult_method, control_column: Some(0), ..MultiplicitySpec::default() },
                ..OneWayAnovaSpec::for_method(anova_method)
            };
            let err_ctrl = run_kind(&sheet, AnalysisKind::OneWayAnova(with_ctrl))
                .expect_err("control_column must not be silently dropped by Games-Howell fallback");
            assert!(matches!(err_ctrl, StatsError::IncompatibleAnalysisSpec { .. }), "got {err_ctrl:?}");

            let with_sel = OneWayAnovaSpec {
                method: anova_method,
                multiplicity: MultiplicitySpec { method: mult_method, selected_pairs: Some(vec![(0, 2)]), ..MultiplicitySpec::default() },
                ..OneWayAnovaSpec::for_method(anova_method)
            };
            let err_sel = run_kind(&sheet, AnalysisKind::OneWayAnova(with_sel))
                .expect_err("selected_pairs must not be silently dropped by Games-Howell fallback");
            assert!(matches!(err_sel, StatsError::IncompatibleAnalysisSpec { .. }), "got {err_sel:?}");

            // All-pairs still maps cleanly to Games-Howell fallback.
            let all_pairs = OneWayAnovaSpec {
                method: anova_method,
                multiplicity: MultiplicitySpec { method: mult_method, ..MultiplicitySpec::default() },
                ..OneWayAnovaSpec::for_method(anova_method)
            };
            let rs = run_kind(&sheet, AnalysisKind::OneWayAnova(all_pairs)).expect("all-pairs fallback succeeds");
            assert_eq!(tab_by_id(&rs, "multiple-comparisons").rows.len(), 3);
        }
    }
}

#[test]
fn parametric_one_way_anova_emits_single_small_sample_checklist_note() {
    use curvebook_stats_core::assumptions::SMALL_SAMPLE_NOTE_TITLE;

    let sheet = col_sheet("ow-small-n", &[("A", &[10.0, 11.0, 12.0]), ("B", &[14.0, 15.0, 16.0]), ("C", &[19.0, 20.0, 21.0])]);
    for method in [
        OneWayMethod::OrdinaryAnova,
        OneWayMethod::LognormalOrdinary,
        OneWayMethod::WelchAnova,
        OneWayMethod::BrownForsytheAndWelch,
        OneWayMethod::LognormalWelch,
        OneWayMethod::LognormalWelchBf,
    ] {
        let rs = run_kind(&sheet, AnalysisKind::OneWayAnova(OneWayAnovaSpec::for_method(method))).unwrap();
        let small_n_count = rs.checklist.iter().filter(|c| c.assumption == SMALL_SAMPLE_NOTE_TITLE).count();
        assert_eq!(small_n_count, 1, "method={method:?} emitted {small_n_count} small-sample checklist entries");
    }
}

#[test]
fn games_howell_reduced_order_model_uses_exact_ols_cell_weights() {
    use curvebook_doc::{Cell, DataSheet, FactorialAnovaSpec, GroupedTable, ResultCell, SubcolumnMode, TableArchetype};

    // 2x2 additive OLS model (`max_interaction_order = 1`): B1 cells have tiny variance while B2
    // cells have huge variance. Under the additive model, the A1 vs A2 simple effect within B1
    // equals the pooled main effect of A, so its variance depends on B2's cells too (SE ≈ 4.45).
    let mut g = GroupedTable::new(SubcolumnMode::RawReplicates(3), 2, 2).unwrap();
    g.row_titles = vec![String::from("B1"), String::from("B2")];
    g.data_sets[0].title = String::from("A1");
    g.data_sets[1].title = String::from("A2");
    let vals: [[[f64; 3]; 2]; 2] = [[[4.9, 5.0, 5.1], [4.9, 5.0, 5.1]], [[-7.0, 8.0, 14.0], [1.0, 12.0, 23.0]]];
    for r in 0..2 {
        for c in 0..2 {
            for s in 0..3 {
                g.data_sets[c].cells[r][s] = Cell::number(vals[r][c][s]);
            }
        }
    }
    let sh = DataSheet::new("gh-additive", "GH Additive", TableArchetype::Grouped(g)).unwrap();
    let rs = run_kind(
        &sh,
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            max_interaction_order: 1,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::GamesHowell, ..MultiplicitySpec::default() },
            ..FactorialAnovaSpec::default()
        }),
    )
    .unwrap();
    let tab =
        rs.tabs.iter().find(|t| t.id.contains("simple") && t.row_labels.iter().any(|l| l.contains("B1"))).expect("simple-effects tab containing B1");
    let b1_idx = tab.row_labels.iter().position(|l| l.contains("B1")).expect("B1 row");
    let se_col = tab.column_headers.iter().position(|h| h.contains("SE")).expect("SE column");
    let p_col = tab.column_headers.iter().position(|h| h.contains("P")).expect("P column");
    let se = match &tab.rows[b1_idx][se_col] {
        ResultCell::Number { value, .. } => *value,
        other => panic!("expected numeric SE, got {other:?}"),
    };
    let p_val = match &tab.rows[b1_idx][p_col] {
        ResultCell::PValue { raw, .. } => *raw,
        ResultCell::Number { value, .. } => *value,
        other => panic!("expected P value, got {other:?}"),
    };
    // oracle: exact analytical closed-form heteroscedastic OLS cell-weight SE = sqrt((0.01 + 0.01 + 117 + 121) / 12).
    assert!((se - 4.4488).abs() < 0.2, "expected exact OLS heteroscedastic SE ≈ 4.45, got {se}");
    assert!(p_val > 0.3, "expected non-significant P > 0.3, got {p_val}");
}

#[test]
fn scheffe_two_level_simple_effects_reports_sidak_footnote() {
    use curvebook_doc::{Cell, DataSheet, FactorialAnovaSpec, GroupedTable, SubcolumnMode, TableArchetype};

    let mut g = GroupedTable::new(SubcolumnMode::RawReplicates(4), 2, 3).unwrap();
    g.row_titles = vec![String::from("R1"), String::from("R2"), String::from("R3")];
    g.data_sets[0].title = String::from("C1");
    g.data_sets[1].title = String::from("C2");
    for (c, ds) in g.data_sets.iter_mut().enumerate() {
        for (r, row) in ds.cells.iter_mut().enumerate() {
            for (s, cell) in row.iter_mut().enumerate() {
                *cell = Cell::number(10.0 + (r as f64) * 2.0 + (c as f64) * 3.0 + (s as f64) * 0.4);
            }
        }
    }
    let sh = DataSheet::new("scheffe-2lvl", "Scheffe 2lvl", TableArchetype::Grouped(g)).unwrap();
    let rs = run_kind(
        &sh,
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::Scheffe, ..MultiplicitySpec::default() },
            ..FactorialAnovaSpec::default()
        }),
    )
    .unwrap();
    let tab = tab_by_id(&rs, "multiple-comparisons-simple-b-within-a");
    let notes = tab.footnotes.join(" ");
    assert!(notes.contains("Correction: Sidak"), "expected Sidak correction footnote, got: {notes}");
    assert!(!notes.contains("Correction: Scheffe"), "must not claim Scheffe when replaced by Sidak: {notes}");
}

#[test]
fn three_way_rm_discloses_reduced_interaction_order_and_rejects_formula() {
    use curvebook_doc::{
        Cell, ChecklistStatus, DataSheet, FactorialAnovaSpec, GroupedTable, RepeatedMeasuresDesign, SubcolumnMode, TableArchetype,
        ThreeWayColumnGrouping,
    };
    use curvebook_stats_core::error::StatsError;

    let mut g = GroupedTable::new(SubcolumnMode::RawReplicates(4), 4, 2).unwrap();
    g.three_way_grouping = Some(ThreeWayColumnGrouping {
        factor_1_name: String::from("Drug"),
        factor_1_levels: [String::from("Ctrl"), String::from("Active")],
        factor_2_name: String::from("Sex"),
        factor_2_levels: [String::from("F"), String::from("M")],
    });
    g.row_factor_title = String::from("Time");
    g.row_titles = vec![String::from("T1"), String::from("T2")];
    for (c, ds) in g.data_sets.iter_mut().enumerate() {
        for (r, row) in ds.cells.iter_mut().enumerate() {
            for (s, cell) in row.iter_mut().enumerate() {
                let v = 10.0 + (r as f64) * 2.0 + (c as f64) * 1.5 + (s as f64) * 0.7 + (((r + c + s) % 3) as f64) * 0.1;
                *cell = Cell::number(v);
            }
        }
    }
    let sh = DataSheet::new("rm3-order", "RM3 Order", TableArchetype::Grouped(g)).unwrap();
    let rs = run_kind(
        &sh,
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            three_way: true,
            repeated_measures: RepeatedMeasuresDesign::RowFactorMatched,
            three_way_rm_factors: Some([false, false, true]),
            max_interaction_order: 2,
            ..FactorialAnovaSpec::default()
        }),
    )
    .unwrap();
    let cl = rs.checklist.iter().find(|c| c.assumption == "Three-way RM interaction order").expect("order disclosure checklist");
    assert_eq!(cl.status, ChecklistStatus::Warn);
    let anova_tab = tab_by_id(&rs, "factorial-anova");
    assert!(
        anova_tab.footnotes.iter().any(|f| f.contains("full three-way factorial model")),
        "expected full three-way disclosure footnote: {:?}",
        anova_tab.footnotes
    );

    let err = run_kind(
        &sh,
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            three_way: true,
            repeated_measures: RepeatedMeasuresDesign::RowFactorMatched,
            three_way_rm_factors: Some([false, false, true]),
            formula: Some(curvebook_doc::ModelFormulaSpec { include_intercept: true, terms: vec![curvebook_doc::FormulaTerm::Main(0)] }),
            ..FactorialAnovaSpec::default()
        }),
    )
    .expect_err("custom formula must be rejected on classical 3-way RM ANOVA");
    assert!(matches!(err, StatsError::IncompatibleAnalysisSpec { .. }), "got {err:?}");
}

#[test]
fn swap_direction_preserves_vs_inside_level_names_and_friedman_marks_asymptotic_p() {
    use curvebook_doc::{
        Cell, ColumnDesignHint, ColumnTable, DataSheet, FactorialAnovaSpec, GroupedTable, RuntimePValueMethod, SubcolumnMode, TableArchetype,
    };

    // 1. CB-1618: Swapping direction with level names containing `" vs. "` must not scramble labels.
    let mut g = GroupedTable::new(SubcolumnMode::RawReplicates(3), 2, 2).unwrap();
    g.row_titles = vec![String::from("R1"), String::from("R2")];
    g.data_sets[0].title = String::from("WT vs. KO");
    g.data_sets[1].title = String::from("X");
    for (c, ds) in g.data_sets.iter_mut().enumerate() {
        for (r, row) in ds.cells.iter_mut().enumerate() {
            for (s, cell) in row.iter_mut().enumerate() {
                *cell = Cell::number(10.0 + (r as f64) * 2.0 + (c as f64) * 4.0 + (s as f64) * 0.3);
            }
        }
    }
    let sh_swap = DataSheet::new("swap-vs", "Swap VS", TableArchetype::Grouped(g)).unwrap();
    let rs_swap = run_kind(
        &sh_swap,
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            swap_direction: true,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::TukeyHsd, ..MultiplicitySpec::default() },
            ..FactorialAnovaSpec::default()
        }),
    )
    .unwrap();
    let mc_b = tab_by_id(&rs_swap, "multiple-comparisons-factor-b");
    assert_eq!(mc_b.row_labels, vec!["X vs. WT vs. KO"], "CB-1618 scrambled swapped label: {:?}", mc_b.row_labels);

    // 2. CB-1619: Friedman result marks p_value_method = AsymptoticChiSquare and adds footnote.
    let mut ct = ColumnTable::new(ColumnDesignHint::PairedRepeatedMeasures, 3, 4).unwrap();
    for s in 0..4 {
        ct.data_sets[0].cells[s][0] = Cell::number(1.0 + s as f64);
        ct.data_sets[1].cells[s][0] = Cell::number(5.0 + s as f64);
        ct.data_sets[2].cells[s][0] = Cell::number(9.0 + s as f64);
    }
    let sh_fr = DataSheet::new("friedman-pm", "Friedman P Method", TableArchetype::Column(ct)).unwrap();
    let rs_fr = run_kind(&sh_fr, AnalysisKind::OneWayAnova(OneWayAnovaSpec::for_method(OneWayMethod::Friedman))).unwrap();
    assert_eq!(rs_fr.p_value_method, Some(RuntimePValueMethod::AsymptoticChiSquare));
    let fr_tab = tab_by_id(&rs_fr, "friedman");
    assert!(fr_tab.footnotes.iter().any(|f| f.contains("asymptotic chi-square")), "footnotes={:?}", fr_tab.footnotes);
}

#[test]
fn rank_posthoc_labels_match_executed_correction_and_missing_rm_reports_reml_assumptions() {
    use curvebook_doc::{Cell, ColumnDesignHint, ColumnTable, DataSheet, OneWayAnovaSpec, OneWayMethod, ResultTabKind, TableArchetype};

    // 1. CB-1855: Kruskal-Wallis with FisherLsd runs unadjusted -> header must be "Unadjusted P",
    // footnote must NOT claim FWER control; HolmBonferroni must name Holm-Bonferroni; TamhaneT2 -> Sidak.
    let mut kw_ct = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 5).unwrap();
    let kw_vals = [[1.0, 2.0, 3.0, 4.0, 5.0], [6.0, 7.0, 8.0, 9.0, 10.0], [15.0, 16.0, 17.0, 18.0, 19.0]];
    for c in 0..3 {
        for r in 0..5 {
            kw_ct.data_sets[c].cells[r][0] = Cell::number(kw_vals[c][r]);
        }
    }
    let sh_kw = DataSheet::new("kw-labels", "KW Labels", TableArchetype::Column(kw_ct)).unwrap();

    // Kruskal-Wallis with MultiplicityMethod::None must omit post-hoc Dunn comparisons entirely.
    let rs_kw_none = run_kind(
        &sh_kw,
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::KruskalWallis,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::None, ..MultiplicitySpec::default() },
            ..OneWayAnovaSpec::for_method(OneWayMethod::KruskalWallis)
        }),
    )
    .unwrap();
    assert!(
        rs_kw_none.tabs.iter().all(|t| t.kind != ResultTabKind::MultipleComparisons),
        "Kruskal-Wallis with MultiplicityMethod::None must not emit Dunn comparisons; tabs={:?}",
        rs_kw_none.tabs.iter().map(|t| &t.title).collect::<Vec<_>>()
    );
    assert!(rs_kw_none.pairwise_comparisons.is_empty(), "Kruskal-Wallis None must emit zero pairwise comparisons");

    let rs_kw_lsd = run_kind(
        &sh_kw,
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::KruskalWallis,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::FisherLsd, ..MultiplicitySpec::default() },
            ..OneWayAnovaSpec::for_method(OneWayMethod::KruskalWallis)
        }),
    )
    .unwrap();
    let mc_lsd = rs_kw_lsd.tabs.iter().find(|t| t.kind == ResultTabKind::MultipleComparisons).expect("KW LSD tab");
    assert!(mc_lsd.column_headers.iter().any(|h| h == "Unadjusted P"), "headers={:?}", mc_lsd.column_headers);
    assert!(!mc_lsd.column_headers.iter().any(|h| h == "Adjusted P"), "headers={:?}", mc_lsd.column_headers);
    let lsd_notes = mc_lsd.footnotes.join(" ");
    assert!(lsd_notes.contains("P values unadjusted"), "footnotes={lsd_notes}");
    assert!(!lsd_notes.contains("controls familywise error rate"), "footnotes={lsd_notes}");

    let rs_kw_holm = run_kind(
        &sh_kw,
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::KruskalWallis,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::HolmBonferroni, ..MultiplicitySpec::default() },
            ..OneWayAnovaSpec::for_method(OneWayMethod::KruskalWallis)
        }),
    )
    .unwrap();
    let mc_holm = rs_kw_holm.tabs.iter().find(|t| t.kind == ResultTabKind::MultipleComparisons).expect("KW Holm tab");
    assert!(mc_holm.column_headers.iter().any(|h| h == "Adjusted P"), "headers={:?}", mc_holm.column_headers);
    assert!(mc_holm.footnotes.join(" ").contains("Correction: Holm"), "footnotes={:?}", mc_holm.footnotes);

    let rs_kw_t2 = run_kind(
        &sh_kw,
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::KruskalWallis,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::TamhaneT2, ..MultiplicitySpec::default() },
            ..OneWayAnovaSpec::for_method(OneWayMethod::KruskalWallis)
        }),
    )
    .unwrap();
    let mc_t2 = rs_kw_t2.tabs.iter().find(|t| t.kind == ResultTabKind::MultipleComparisons).expect("KW TamhaneT2 tab");
    assert!(mc_t2.footnotes.join(" ").contains("Correction: Sidak"), "footnotes={:?}", mc_t2.footnotes);

    // Friedman with FisherLsd and HolmBonferroni also match executed correction.
    let mut fr_ct = ColumnTable::new(ColumnDesignHint::PairedRepeatedMeasures, 3, 5).unwrap();
    for s in 0..5 {
        fr_ct.data_sets[0].cells[s][0] = Cell::number(1.0 + s as f64);
        fr_ct.data_sets[1].cells[s][0] = Cell::number(5.0 + s as f64);
        fr_ct.data_sets[2].cells[s][0] = Cell::number(12.0 + s as f64);
    }
    let sh_fr = DataSheet::new("fr-labels", "Friedman Labels", TableArchetype::Column(fr_ct)).unwrap();
    let rs_fr_lsd = run_kind(
        &sh_fr,
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::Friedman,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::FisherLsd, ..MultiplicitySpec::default() },
            ..OneWayAnovaSpec::for_method(OneWayMethod::Friedman)
        }),
    )
    .unwrap();
    let fr_mc_lsd = rs_fr_lsd.tabs.iter().find(|t| t.kind == ResultTabKind::MultipleComparisons).expect("Friedman LSD tab");
    assert!(fr_mc_lsd.column_headers.iter().any(|h| h == "Unadjusted P"), "headers={:?}", fr_mc_lsd.column_headers);
    assert!(!fr_mc_lsd.footnotes.join(" ").contains("controls familywise error rate"), "footnotes={:?}", fr_mc_lsd.footnotes);

    // 2. CB-1724: RM one-way ANOVA with a blank cell switches to mixed-effects REML and emits REML/MAR assumptions.
    let mut rm_ct = ColumnTable::new(ColumnDesignHint::PairedRepeatedMeasures, 3, 5).unwrap();
    for s in 0..5 {
        rm_ct.data_sets[0].cells[s][0] = Cell::number(10.0 + s as f64 * 1.5);
        rm_ct.data_sets[1].cells[s][0] = Cell::number(14.0 + s as f64 * 1.5 + (s % 2) as f64 * 0.3);
        rm_ct.data_sets[2].cells[s][0] = Cell::number(20.0 + s as f64 * 1.5 + (s % 3) as f64 * 0.2);
    }
    rm_ct.data_sets[2].cells[4][0] = Cell::empty();
    let sh_rm = DataSheet::new("rm-missing", "RM Missing", TableArchetype::Column(rm_ct)).unwrap();
    let rs_rm = run_kind(
        &sh_rm,
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::RepeatedMeasures,
            sphericity_correction: curvebook_doc::RmSphericityCorrection::GreenhouseGeisser,
            mixed_effects_reml: false,
            ..OneWayAnovaSpec::for_method(OneWayMethod::RepeatedMeasures)
        }),
    )
    .unwrap();
    let assump =
        rs_rm.checklist.iter().find(|c| c.assumption == "Null hypothesis and supporting assumptions").expect("stated assumptions checklist item");
    assert!(assump.diagnostic_metric.as_deref().unwrap_or("").contains("REML"), "metric={:?}", assump.diagnostic_metric);
    assert!(assump.explanation.contains("MAR"), "explanation={}", assump.explanation);
    assert!(!assump.explanation.contains("classical F assumes sphericity"), "explanation={}", assump.explanation);
}

#[test]
fn repeated_measures_none_emits_no_pairwise_tab_with_or_without_sphericity_correction() {
    use curvebook_doc::ColumnDesignHint;

    let sheet = crate::common::col_sheet_hint(
        "rm-none",
        ColumnDesignHint::PairedRepeatedMeasures,
        &[("A", &[10.0, 11.0, 9.5, 12.0, 10.5, 11.0]), ("B", &[14.0, 15.5, 13.5, 16.0, 15.0, 14.2]), ("C", &[20.0, 21.0, 19.0, 24.0, 20.5, 19.5])],
    );
    for geisser_greenhouse in [false, true] {
        let run = |method| {
            let mut spec = OneWayAnovaSpec::for_method(OneWayMethod::RepeatedMeasures);
            spec.sphericity_correction = if geisser_greenhouse {
                curvebook_doc::RmSphericityCorrection::GreenhouseGeisser
            } else {
                curvebook_doc::RmSphericityCorrection::None
            };
            spec.multiplicity.method = method;
            run_kind(&sheet, AnalysisKind::OneWayAnova(spec)).expect("repeated-measures ANOVA")
        };
        let none = run(MultiplicityMethod::None);
        assert!(none.pairwise_comparisons.is_empty(), "gg={geisser_greenhouse}: {:?}", none.pairwise_comparisons);
        assert!(!none.tabs.iter().any(|t| t.kind == curvebook_doc::ResultTabKind::MultipleComparisons), "gg={geisser_greenhouse}");
        assert_eq!(run(MultiplicityMethod::HolmSidak).pairwise_comparisons.len(), 3, "gg={geisser_greenhouse}");
    }
}

#[test]
fn factorial_reml_rejects_unequal_variance_follow_ups() {
    use curvebook_doc::{Cell, FactorialAnovaSpec, RepeatedMeasuresDesign, TableArchetype};
    use curvebook_stats_core::error::StatsError;

    let mut sheet = crate::common::build_grouped_grid("reml-gh", 2, 3, 5);
    let TableArchetype::Grouped(table) = &mut sheet.archetype else { panic!("grouped fixture") };
    table.data_sets[2].cells[1][4] = Cell::empty();
    let run = |method| {
        let mut spec = FactorialAnovaSpec {
            mixed_effects_reml: true,
            fit_reml_on_missing: true,
            repeated_measures: RepeatedMeasuresDesign::RowFactorMatched,
            ..Default::default()
        };
        spec.multiplicity.method = method;
        run_kind(&sheet, AnalysisKind::FactorialAnova(spec))
    };
    for method in [MultiplicityMethod::GamesHowell, MultiplicityMethod::TamhaneT2, MultiplicityMethod::DunnettT3] {
        let err = run(method).expect_err("one pooled covariance cannot support an unequal-variance procedure");
        assert!(matches!(err, StatsError::IncompatibleAnalysisSpec { .. }), "{method:?}: {err:?}");
    }
    for method in [MultiplicityMethod::TukeyHsd, MultiplicityMethod::Sidak] {
        assert!(!run(method).expect("supported follow-up").pairwise_comparisons.is_empty(), "{method:?}");
    }
}

#[test]
fn analysis_defaults_row_tests_one_way_effect_sizes_and_rationales() {
    use curvebook_doc::{
        ALL_STATISTICAL_DEFAULT_RATIONALES, FactorialAnovaSpec, RepeatedMeasuresDesign, RmSphericityCorrection, default_rationales_for_kind,
        statistical_default_rationale,
    };

    // 1. MultipleRowTestsSpec::default() defaults to Welch (assume_equal_sd = false).
    let mr_default = MultipleRowTestsSpec::default();
    assert!(!mr_default.assume_equal_sd, "new MultipleRowTestsSpec must default to Welch (assume_equal_sd = false)");
    let mr_student = MultipleRowTestsSpec { assume_equal_sd: true, ..MultipleRowTestsSpec::default() };

    // 2. OneWayAnovaSpec::for_method enables compute_effect_sizes by default.
    let ow_default = OneWayAnovaSpec::default();
    assert!(ow_default.compute_effect_sizes, "OneWayAnovaSpec::default() must enable compute_effect_sizes");
    for method in
        [OneWayMethod::WelchAnova, OneWayMethod::OrdinaryAnova, OneWayMethod::RepeatedMeasures, OneWayMethod::KruskalWallis, OneWayMethod::Friedman]
    {
        assert!(OneWayAnovaSpec::for_method(method).compute_effect_sizes, "for_method({method:?}) must enable compute_effect_sizes");
    }
    let sheet = col_sheet("ow-es-default", &[("A", &[10.0, 11.0, 12.0, 10.5]), ("B", &[15.0, 16.0, 14.5, 15.5]), ("C", &[22.0, 21.0, 23.0, 22.5])]);
    // SP1.1 / SPD7: Default Welch one-way ANOVA omits un-intervaled omnibus eta^2 / omega^2 and
    // carries effect-size inference via pairwise Games-Howell / Holm-Welch differences + CIs.
    let rs_welch = run_kind(&sheet, AnalysisKind::OneWayAnova(OneWayAnovaSpec::default())).unwrap();
    assert!(
        rs_welch.lookup_scalar("Eta squared", None).is_none() && rs_welch.lookup_scalar("Omega squared", None).is_none(),
        "Welch one-way ANOVA must omit un-intervaled omnibus eta^2 / omega^2; scalars={:?}",
        rs_welch.scalars.iter().map(|s| &s.key).collect::<Vec<_>>()
    );
    assert!(rs_welch.tabs.iter().all(|t| t.id != "effect-sizes"));
    let welch_tab = tab_by_id(&rs_welch, "welch-anova");
    assert!(
        welch_tab.footnotes.iter().any(|f| f.contains("equal-variance noncentral-F") && f.contains("Games-Howell")),
        "Welch ANOVA must note why omnibus eta^2/omega^2 are omitted: {:?}",
        welch_tab.footnotes
    );
    // OrdinaryAnova keeps intervaled eta^2 / omega^2 + CIs enabled by default.
    let rs_ord = run_kind(&sheet, AnalysisKind::OneWayAnova(OneWayAnovaSpec::for_method(OneWayMethod::OrdinaryAnova))).unwrap();
    assert!(
        rs_ord.scalars.iter().any(|s| s.key == "Eta squared") && rs_ord.scalars.iter().any(|s| s.key == "Omega squared"),
        "OrdinaryAnova default must compute intervaled effect sizes; scalars={:?}",
        rs_ord.scalars.iter().map(|s| &s.key).collect::<Vec<_>>()
    );
    let ord_tab = tab_by_id(&rs_ord, "anova-table");
    assert!(ord_tab.column_headers.iter().any(|h| h.contains("CI (eta^2)")), "headers={:?}", ord_tab.column_headers);
    assert!(ord_tab.column_headers.iter().any(|h| h.contains("CI (omega^2)")), "headers={:?}", ord_tab.column_headers);

    // 3. Rationale registry includes Greenhouse-Geisser sphericity and MultipleRowTTests Welch.
    let gg_rat = statistical_default_rationale("greenhouse_geisser_sphericity").expect("missing greenhouse_geisser_sphericity rationale");
    assert!(ALL_STATISTICAL_DEFAULT_RATIONALES.contains(gg_rat));
    assert!(!gg_rat.brief_rationale.is_empty() && !gg_rat.reviewer_sentence.is_empty());

    let mr_welch_ids: Vec<&str> = default_rationales_for_kind(&AnalysisKind::MultipleRowTTests(mr_default)).iter().map(|r| r.id).collect();
    assert!(mr_welch_ids.contains(&"welch_unpaired"), "default MultipleRowTTests must show welch_unpaired rationale, got {mr_welch_ids:?}");
    let mr_student_ids: Vec<&str> = default_rationales_for_kind(&AnalysisKind::MultipleRowTTests(mr_student)).iter().map(|r| r.id).collect();
    assert!(!mr_student_ids.contains(&"welch_unpaired"), "Student MultipleRowTTests must not show welch_unpaired rationale");

    let ow_rm_gg_ids: Vec<&str> = default_rationales_for_kind(&AnalysisKind::OneWayAnova(OneWayAnovaSpec {
        sphericity_correction: RmSphericityCorrection::GreenhouseGeisser,
        ..OneWayAnovaSpec::for_method(OneWayMethod::RepeatedMeasures)
    }))
    .iter()
    .map(|r| r.id)
    .collect();
    assert!(ow_rm_gg_ids.contains(&"greenhouse_geisser_sphericity"), "RM one-way GG must include sphericity rationale: {ow_rm_gg_ids:?}");

    let fac_rm_gg_ids: Vec<&str> = default_rationales_for_kind(&AnalysisKind::FactorialAnova(FactorialAnovaSpec {
        repeated_measures: RepeatedMeasuresDesign::RowFactorMatched,
        sphericity_correction: RmSphericityCorrection::GreenhouseGeisser,
        ..FactorialAnovaSpec::default()
    }))
    .iter()
    .map(|r| r.id)
    .collect();
    assert!(fac_rm_gg_ids.contains(&"greenhouse_geisser_sphericity"), "RM factorial GG must include sphericity rationale: {fac_rm_gg_ids:?}");

    let fac_rm_none_ids: Vec<&str> = default_rationales_for_kind(&AnalysisKind::FactorialAnova(FactorialAnovaSpec {
        repeated_measures: RepeatedMeasuresDesign::RowFactorMatched,
        sphericity_correction: RmSphericityCorrection::None,
        ..FactorialAnovaSpec::default()
    }))
    .iter()
    .map(|r| r.id)
    .collect();
    assert!(!fac_rm_none_ids.contains(&"greenhouse_geisser_sphericity"));
}

/// A chosen factor with one level holding data has no effect to estimate. It is left out of the
/// post-hoc contrasts, as it is from the fitted model, so factor A gives its one-way results.
#[test]
fn factor_with_a_single_observed_level_is_left_out_of_post_hoc_comparisons() {
    let y = [4.0, 5.0, 6.5, 7.0, 8.0, 9.5, 12.0, 11.0, 13.5];
    let text = |f: &dyn Fn(usize) -> &'static str| -> Vec<Cell> { (0..9).map(|i| Cell::text(f(i))).collect() };
    let factor = Some(VariableRole::Categorical);
    let (a, one) = (text(&|i| ["A0", "A1", "A2"][i / 3]), text(&|_| "only"));
    let sheet = mv_cells_sheet("one-level", &[("Y", Some(VariableRole::Continuous), &y.map(Cell::number)), ("A", factor, &a), ("One", factor, &one)]);
    let one_way_sheet = col_sheet("one-way", &[("A0", &y[..3]), ("A1", &y[3..6]), ("A2", &y[6..])]);
    let run = |columns: &[usize], mult: MultiplicitySpec, control_factor: Option<usize>, mode: FactorialComparisonFamilyMode| {
        let spec = FactorialAnovaSpec {
            response_column: Some(0),
            multifactor_columns: columns.to_vec(),
            multiplicity: mult,
            control_factor,
            comparison_family_mode: mode,
            ..FactorialAnovaSpec::default()
        };
        run_kind(&sheet, AnalysisKind::FactorialAnova(spec))
    };
    let methods = [
        MultiplicityMethod::None,
        MultiplicityMethod::TukeyHsd,
        MultiplicityMethod::Dunnett { control_column: 0 },
        MultiplicityMethod::Bonferroni,
        MultiplicityMethod::HolmSidak,
        MultiplicityMethod::GamesHowell,
    ];
    for method in methods {
        let mult = MultiplicitySpec { method, ..MultiplicitySpec::default() };
        let one_way = run_kind(
            &one_way_sheet,
            AnalysisKind::OneWayAnova(OneWayAnovaSpec { multiplicity: mult.clone(), ..OneWayAnovaSpec::for_method(OneWayMethod::OrdinaryAnova) }),
        )
        .unwrap();
        for columns in [[1, 2], [2, 1]] {
            for control_factor in [None, Some(usize::from(columns[0] == 2))] {
                let label = format!("{method:?} columns={columns:?} control_factor={control_factor:?}");
                let res =
                    run(&columns, mult.clone(), control_factor, FactorialComparisonFamilyMode::Standard).unwrap_or_else(|e| panic!("{label}: {e}"));
                assert_close(scalar(&res, "A: F"), scalar(&one_way, "F"), 1e-10, &label);
                assert!(scalar_opt(&res, "One: F", None).is_none(), "{label}: a one-level factor has no F");
                let pairs =
                    |r: &ResultSheet| -> Vec<(Option<f64>, f64)> { r.pairwise_comparisons.iter().map(|p| (p.estimate_diff, p.raw_p_or_q)).collect() };
                let (got, expected) = (pairs(&res), pairs(&one_way));
                // `None` lists no pairs in a factorial ANOVA and unadjusted ones in a one-way ANOVA.
                assert_eq!(got.is_empty(), method == MultiplicityMethod::None, "{label}");
                // Marginal comparisons of A, then A within the only level of the other factor.
                for family in got.chunks(expected.len()) {
                    assert_eq!(family.len(), expected.len(), "{label}");
                    for (&(d, p), &(ed, ep)) in family.iter().zip(&expected) {
                        assert_close(d.unwrap().abs(), ed.unwrap().abs(), 1e-10, &label);
                        assert_close(p, ep, 1e-6, &label);
                    }
                }
            }
        }
        for mode in [
            FactorialComparisonFamilyMode::CellsDifferingByOneFactor,
            FactorialComparisonFamilyMode::PerSliceFamilies,
            FactorialComparisonFamilyMode::TwoFactorFamilies,
            FactorialComparisonFamilyMode::SingleGrandFamily,
        ] {
            if !factorial_family_mode_is_supported(mode, &mult) {
                continue;
            }
            let res = run(&[1, 2], mult.clone(), None, mode).unwrap_or_else(|e| panic!("{method:?} {mode:?}: {e}"));
            assert_all_sheet_numbers_finite(&res, &format!("{method:?} {mode:?}"));
        }
    }
    // The one-level factor holds no second level to compare a control with.
    let dunnett = MultiplicitySpec { method: MultiplicityMethod::Dunnett { control_column: 0 }, ..MultiplicitySpec::default() };
    let err = run(&[1, 2], dunnett, Some(1), FactorialComparisonFamilyMode::Standard).unwrap_err();
    assert!(matches!(err, StatsError::InsufficientSampleSize { context: "control factor levels", required: 2, actual: 1 }), "{err:?}");
}

#[test]
fn two_way_simple_effects_interaction_note_covers_all_four_gelman_stern_cases() {
    use curvebook_doc::{
        Cell, ChecklistStatus, DataSheet, FactorialAnovaSpec, GroupedTable, MultiplicityMethod, MultiplicitySpec, SubcolumnMode, TableArchetype,
    };

    fn make_2x2(id: &str, cells: [[&[f64]; 2]; 2]) -> DataSheet {
        let n_rep = cells[0][0].len();
        let mut gt = GroupedTable::new(SubcolumnMode::RawReplicates(n_rep), 2, 2).unwrap();
        gt.row_factor_title = String::from("Condition");
        gt.column_factor_title = String::from("Treatment");
        gt.row_titles = vec![String::from("Level1"), String::from("Level2")];
        gt.data_sets[0].title = String::from("Ctrl");
        gt.data_sets[1].title = String::from("Drug");
        for r in 0..2 {
            for c in 0..2 {
                for (s, &v) in cells[r][c].iter().enumerate() {
                    gt.data_sets[c].cells[r][s] = Cell::number(v);
                }
            }
        }
        DataSheet::new(id, id, TableArchetype::Grouped(gt)).unwrap()
    }

    let mult = MultiplicitySpec { method: MultiplicityMethod::Sidak, ..MultiplicitySpec::default() };

    // Case 1 (positive): non-significant interaction (p_int >= 0.05) AND split significance for
    // Drug vs Ctrl across Level1 (significant) vs Level2 (not significant).
    // With MS_resid = 2.0 (n = 5/cell, SE_diff = 0.8944): Level1 diff = 2.6 (t = 2.91, Sidak P < 0.05),
    // Level2 diff = 1.2 (t = 1.34, Sidak P > 0.30); diff-of-diffs = 1.4 -> t_int = 1.11, p_int ~ 0.28 >= 0.05.
    let sh_case1 = make_2x2(
        "gs-case1",
        [[&[8.0, 10.0, 12.0, 10.0, 10.0], &[10.6, 12.6, 14.6, 12.6, 12.6]], [&[8.0, 10.0, 12.0, 10.0, 10.0], &[9.2, 11.2, 13.2, 11.2, 11.2]]],
    );
    let rs1 = run_kind(&sh_case1, AnalysisKind::FactorialAnova(FactorialAnovaSpec { multiplicity: mult.clone(), ..FactorialAnovaSpec::default() }))
        .unwrap();
    let p_int1 = rs1.lookup_scalar("Condition × Treatment: P", None).expect("interaction P");
    assert!(p_int1 >= 0.05, "Case 1 requires p_int >= 0.05, got {p_int1}");
    let gs_items1: Vec<_> = rs1.checklist.iter().filter(|c| c.assumption == "Simple effects vs. interaction").collect();
    assert_eq!(gs_items1.len(), 1, "Case 1 must emit exactly one Gelman & Stern checklist item");
    assert_eq!(gs_items1[0].status, ChecklistStatus::Info);
    assert!(
        gs_items1[0].explanation.starts_with("One slice comparison crossed the P < 0.05 threshold while another did not; the interaction test (P = ")
            && gs_items1[0].explanation.ends_with(") directly evaluates whether the effect differs across levels (Gelman & Stern, 2006)."),
        "unexpected wording: {}",
        gs_items1[0].explanation
    );
    assert!(
        !gs_items1[0].explanation.contains("is significant") && !gs_items1[0].explanation.contains("not significant"),
        "SP4/SP7.2: generated prose must not declare a level significant/not significant: {}",
        gs_items1[0].explanation
    );
    let simple_b = tab_by_id(&rs1, "multiple-comparisons-simple-b-within-a");
    assert!(
        simple_b.footnotes.iter().any(|f| f.contains(&gs_items1[0].explanation)),
        "simple-effects tab must carry the Gelman & Stern footnote: {:?}",
        simple_b.footnotes
    );

    // Case 2 (negative): significant interaction (p_int < 0.05) with split significance -> NO note.
    let sh_case2 = make_2x2(
        "gs-case2",
        [[&[9.0, 10.0, 11.0, 10.0, 10.0], &[24.0, 25.0, 26.0, 25.0, 25.0]], [&[9.0, 10.0, 11.0, 10.0, 10.0], &[9.1, 10.1, 11.1, 10.1, 10.1]]],
    );
    let rs2 = run_kind(&sh_case2, AnalysisKind::FactorialAnova(FactorialAnovaSpec { multiplicity: mult.clone(), ..FactorialAnovaSpec::default() }))
        .unwrap();
    let p_int2 = rs2.lookup_scalar("Condition × Treatment: P", None).expect("interaction P");
    assert!(p_int2 < 0.05, "Case 2 requires p_int < 0.05, got {p_int2}");
    assert!(rs2.checklist.iter().all(|c| c.assumption != "Simple effects vs. interaction"), "Case 2 must not emit note");
    assert!(
        tab_by_id(&rs2, "multiple-comparisons-simple-b-within-a").footnotes.iter().all(|f| !f.contains("Gelman & Stern")),
        "Case 2 tab must not carry note"
    );

    // Case 3a (negative): non-significant interaction AND both slices significant -> NO note.
    let sh_case3a = make_2x2(
        "gs-case3a",
        [[&[9.0, 10.0, 11.0, 10.0, 10.0], &[19.0, 20.0, 21.0, 20.0, 20.0]], [&[9.0, 10.0, 11.0, 10.0, 10.0], &[18.8, 19.8, 20.8, 19.8, 19.8]]],
    );
    let rs3a = run_kind(&sh_case3a, AnalysisKind::FactorialAnova(FactorialAnovaSpec { multiplicity: mult.clone(), ..FactorialAnovaSpec::default() }))
        .unwrap();
    assert!(rs3a.lookup_scalar("Condition × Treatment: P", None).unwrap() >= 0.05);
    assert!(rs3a.checklist.iter().all(|c| c.assumption != "Simple effects vs. interaction"), "Case 3a (both sig) must not emit note");

    // Case 3b (negative): non-significant interaction AND neither slice significant -> NO note.
    let sh_case3b = make_2x2(
        "gs-case3b",
        [[&[8.0, 10.0, 12.0, 10.0, 10.0], &[8.5, 10.5, 12.5, 10.5, 10.5]], [&[8.0, 10.0, 12.0, 10.0, 10.0], &[8.2, 10.2, 12.2, 10.2, 10.2]]],
    );
    let rs3b = run_kind(&sh_case3b, AnalysisKind::FactorialAnova(FactorialAnovaSpec { multiplicity: mult.clone(), ..FactorialAnovaSpec::default() }))
        .unwrap();
    assert!(rs3b.lookup_scalar("Condition × Treatment: P", None).unwrap() >= 0.05);
    assert!(rs3b.checklist.iter().all(|c| c.assumption != "Simple effects vs. interaction"), "Case 3b (neither sig) must not emit note");

    // Case 4 (negative): additive model without interaction term (max_interaction_order = 1 -> p_int = None) -> NO note.
    let rs4 = run_kind(
        &sh_case1,
        AnalysisKind::FactorialAnova(FactorialAnovaSpec { max_interaction_order: 1, multiplicity: mult, ..FactorialAnovaSpec::default() }),
    )
    .unwrap();
    assert!(rs4.lookup_scalar("Condition × Treatment: P", None).is_none());
    assert!(rs4.checklist.iter().all(|c| c.assumption != "Simple effects vs. interaction"), "Case 4 (no interaction term) must not emit note");
}

#[test]
fn per_slice_families_reports_global_fwer_upper_bound_while_two_factor_and_fdr_do_not() {
    use curvebook_doc::{
        Cell, ChecklistStatus, DataSheet, FactorialAnovaSpec, FactorialComparisonFamilyMode, GroupedTable, MultiplicityMethod, MultiplicitySpec,
        SubcolumnMode, TableArchetype,
    };

    // 3 rows (Time: T1, T2, T3) x 3 columns (Dose: D0, D1, D2), 3 replicates per cell -> S = 3 slices per factor.
    let mut gt = GroupedTable::new(SubcolumnMode::RawReplicates(3), 3, 3).unwrap();
    gt.row_factor_title = String::from("Time");
    gt.column_factor_title = String::from("Dose");
    gt.row_titles = vec![String::from("T1"), String::from("T2"), String::from("T3")];
    gt.data_sets[0].title = String::from("D0");
    gt.data_sets[1].title = String::from("D1");
    gt.data_sets[2].title = String::from("D2");
    for (c, ds) in gt.data_sets.iter_mut().enumerate() {
        for (r, row) in ds.cells.iter_mut().enumerate() {
            for (s, cell) in row.iter_mut().enumerate() {
                *cell = Cell::number(10.0 + (r as f64) * 2.0 + (c as f64) * 4.0 + (s as f64) * 0.4);
            }
        }
    }
    let sh = DataSheet::new("fwer-3x3", "fwer-3x3", TableArchetype::Grouped(gt)).unwrap();

    // 1. Positive: PerSliceFamilies with FWER (TukeyHsd) on 3x3 emits S = 3,
    // S * alpha = 0.1500, table-wide FWER upper bound <= 0.1500, and Per-Slice Simultaneous CI disclosure.
    let rs_tukey = run_kind(
        &sh,
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            comparison_family_mode: FactorialComparisonFamilyMode::PerSliceFamilies,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::TukeyHsd, ..MultiplicitySpec::default() },
            ..FactorialAnovaSpec::default()
        }),
    )
    .unwrap();
    let bound_items: Vec<_> = rs_tukey.checklist.iter().filter(|c| c.assumption.starts_with("Per-slice family-wise error upper bound")).collect();
    assert_eq!(bound_items.len(), 2, "TukeyHsd: expected one per-slice FWER bound item per factor");
    for item in &bound_items {
        assert_eq!(item.status, ChecklistStatus::Info);
        let m = item.diagnostic_metric.as_deref().unwrap_or("");
        assert!(m.contains("S = 3") && m.contains("0.1500") && m.contains("upper bound"), "metric={m}");
        assert!(
            item.explanation.contains("3 separate slice families")
                && item.explanation.contains("S * alpha = 0.1500")
                && item.explanation.contains("upper bound is <= 0.1500"),
            "expl={}",
            item.explanation
        );
    }
    let slice_tab = tab_by_id(&rs_tukey, "multiple-comparisons-per-slice-factor-2");
    assert!(
        slice_tab.column_headers.iter().any(|h| h == "95% Per-Slice Simultaneous CI of Diff."),
        "3x3 PerSliceFamilies Tukey must qualify CI as Per-Slice Simultaneous: {:?}",
        slice_tab.column_headers
    );
    let slice_notes = slice_tab.footnotes.join(" ");
    assert!(
        slice_notes.contains("3 separate per-slice families (3 comparison(s) per slice; all 9 comparisons reported)")
            && slice_notes.contains("simultaneous within each slice family (per-slice 95% coverage, not table-wide across slices)")
            && slice_notes.contains("S * alpha = 0.1500")
            && slice_notes.contains("upper bound is <= 0.1500"),
        "footnotes={slice_notes}"
    );

    // 1b. PerSliceFamilies on 2x2 (1 comparison per slice): CI header & footnote must say Marginal, not Simultaneous.
    let mut gt2 = GroupedTable::new(SubcolumnMode::RawReplicates(3), 2, 2).unwrap();
    gt2.row_titles = vec![String::from("R1"), String::from("R2")];
    gt2.data_sets[0].title = String::from("C1");
    gt2.data_sets[1].title = String::from("C2");
    for (c, ds) in gt2.data_sets.iter_mut().enumerate() {
        for (r, row) in ds.cells.iter_mut().enumerate() {
            for (s, cell) in row.iter_mut().enumerate() {
                *cell = Cell::number(5.0 + (r as f64) + (c as f64) * 3.0 + (s as f64) * 0.2);
            }
        }
    }
    let sh2 = DataSheet::new("fwer-2x2", "fwer-2x2", TableArchetype::Grouped(gt2)).unwrap();
    let rs_2x2 = run_kind(
        &sh2,
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            comparison_family_mode: FactorialComparisonFamilyMode::PerSliceFamilies,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::Sidak, ..MultiplicitySpec::default() },
            ..FactorialAnovaSpec::default()
        }),
    )
    .unwrap();
    let tab_2x2 = tab_by_id(&rs_2x2, "multiple-comparisons-per-slice-factor-2");
    assert!(
        tab_2x2.column_headers.iter().any(|h| h == "95% Marginal CI of Diff."),
        "2x2 PerSliceFamilies (1 comparison/slice) must label CI as Marginal: {:?}",
        tab_2x2.column_headers
    );
    let notes_2x2 = tab_2x2.footnotes.join(" ");
    assert!(
        notes_2x2.contains("2 separate per-slice families (1 comparison(s) per slice; all 2 comparisons reported)")
            && notes_2x2.contains("Intervals are marginal")
            && !notes_2x2.contains("family-wide 95% coverage"),
        "2x2 PerSliceFamilies footnotes must not contradict per-slice semantics: {notes_2x2}"
    );

    // 2. Negative: FisherLsd (unadjusted) does NOT control within-slice FWER -> NO FWER upper bound.
    let rs_lsd = run_kind(
        &sh,
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            comparison_family_mode: FactorialComparisonFamilyMode::PerSliceFamilies,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::FisherLsd, ..MultiplicitySpec::default() },
            ..FactorialAnovaSpec::default()
        }),
    )
    .unwrap();
    assert!(
        rs_lsd.checklist.iter().all(|c| !c.assumption.starts_with("Per-slice family-wise error upper bound")),
        "FisherLsd PerSliceFamilies must not claim an FWER upper bound"
    );

    // 3. Negative: TwoFactorFamilies adjusts across the factor family -> NO per-slice FWER upper bound.
    let rs_two = run_kind(
        &sh,
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            comparison_family_mode: FactorialComparisonFamilyMode::TwoFactorFamilies,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::TukeyHsd, ..MultiplicitySpec::default() },
            ..FactorialAnovaSpec::default()
        }),
    )
    .unwrap();
    assert!(
        rs_two.checklist.iter().all(|c| !c.assumption.starts_with("Per-slice family-wise error upper bound")),
        "TwoFactorFamilies must not emit per-slice FWER upper bound"
    );

    // 4. Negative: PerSliceFamilies with FDR (BenjaminiHochbergFdr) -> NO per-slice FWER upper bound.
    let rs_fdr = run_kind(
        &sh,
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            comparison_family_mode: FactorialComparisonFamilyMode::PerSliceFamilies,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::BenjaminiHochbergFdr, ..MultiplicitySpec::default() },
            ..FactorialAnovaSpec::default()
        }),
    )
    .unwrap();
    assert!(
        rs_fdr.checklist.iter().all(|c| !c.assumption.starts_with("Per-slice family-wise error upper bound")),
        "FDR PerSliceFamilies must not emit FWER upper bound"
    );
}

#[test]
fn welch_anova_effect_size_footnote_gates_ci_claim_on_executed_intervals() {
    use curvebook_doc::{MultiplicityMethod, MultiplicitySpec, OneWayAnovaSpec, OneWayMethod};

    let sheet =
        col_sheet("ow-welch-ci-note", &[("A", &[10.0, 11.0, 12.0, 10.5]), ("B", &[15.0, 16.0, 14.5, 15.5]), ("C", &[22.0, 21.0, 23.0, 22.5])]);
    let extract_omission_footnote = |method: MultiplicityMethod, report_ci: bool| -> String {
        let mut spec = OneWayAnovaSpec::for_method(OneWayMethod::WelchAnova);
        spec.multiplicity = MultiplicitySpec { method, report_confidence_intervals: report_ci, ..MultiplicitySpec::default() };
        let rs = run_kind(&sheet, AnalysisKind::OneWayAnova(spec)).unwrap();
        tab_by_id(&rs, "welch-anova")
            .footnotes
            .iter()
            .find(|f| f.contains("equal-variance noncentral-F"))
            .cloned()
            .expect("expected Welch omnibus effect-size omission footnote")
    };

    // 1. Welch + Games-Howell with report_confidence_intervals: true -> CI claim present.
    let gh_ci = extract_omission_footnote(MultiplicityMethod::GamesHowell, true);
    assert!(
        gh_ci.contains("pairwise Games-Howell mean differences with confidence intervals carry effect-size inference."),
        "Games-Howell with CIs enabled must note confidence intervals: {gh_ci}"
    );

    // 2. Welch + Games-Howell with report_confidence_intervals: false -> NO pairwise CI claim.
    let gh_no_ci = extract_omission_footnote(MultiplicityMethod::GamesHowell, false);
    assert!(
        gh_no_ci.contains("pairwise Games-Howell mean differences carry effect-size inference.") && !gh_no_ci.contains("with confidence intervals"),
        "Games-Howell with report_confidence_intervals=false must not claim CIs: {gh_no_ci}"
    );

    // 3. Welch + Holm-Bonferroni (omits CIs even when report_confidence_intervals: true) -> NO pairwise CI claim.
    let holm_note = extract_omission_footnote(MultiplicityMethod::HolmBonferroni, true);
    assert!(
        holm_note.contains("pairwise Holm-Welch mean differences carry effect-size inference.") && !holm_note.contains("with confidence intervals"),
        "Holm-Bonferroni omits CIs and must not claim CIs: {holm_note}"
    );

    // 4. Welch + Holm-Sidak, BH-FDR, and None -> NO pairwise CI claim.
    for method in [MultiplicityMethod::HolmSidak, MultiplicityMethod::BenjaminiHochbergFdr, MultiplicityMethod::None] {
        let note = extract_omission_footnote(method, true);
        assert!(!note.contains("with confidence intervals"), "{method:?} must not falsely claim pairwise CIs: {note}");
    }
}

#[test]
fn saved_two_way_anova_all_pairs_ignores_leftover_control_factor() {
    use curvebook_doc::{
        Cell, DataSheet, FactorialAnovaSpec, FactorialComparisonFamilyMode, GroupedTable, MultiplicityMethod, MultiplicitySpec, SubcolumnMode,
        TableArchetype,
    };

    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(3), 3, 2).unwrap();
    grp.row_titles = vec!["Low".into(), "High".into()];
    for (c, ds) in grp.data_sets.iter_mut().enumerate() {
        ds.title = format!("Col{c}");
        for (r, row) in ds.cells.iter_mut().enumerate() {
            for (s, cell) in row.iter_mut().enumerate() {
                *cell = Cell::number(10.0 + (r as f64) * 4.0 + (c as f64) * 3.0 + (s as f64) * 0.5);
            }
        }
    }
    let sheet = DataSheet::new("grp-saved-all-pairs", "TwoWay", TableArchetype::Grouped(grp)).unwrap();

    // Legacy saved 2-way ANOVA with Tukey all-pairs and leftover `control_factor: Some(1)` (and `all_pairs_factor: None`)
    // MUST still compare BOTH factors (identical to `control_factor: None`).
    let baseline_std = FactorialAnovaSpec {
        multiplicity: MultiplicitySpec { method: MultiplicityMethod::TukeyHsd, ..MultiplicitySpec::default() },
        comparison_family_mode: FactorialComparisonFamilyMode::Standard,
        control_factor: None,
        all_pairs_factor: None,
        ..FactorialAnovaSpec::default()
    };
    let legacy_std = FactorialAnovaSpec { control_factor: Some(1), ..baseline_std.clone() };
    let res_base = run_kind(&sheet, AnalysisKind::FactorialAnova(baseline_std)).unwrap();
    let res_legacy = run_kind(&sheet, AnalysisKind::FactorialAnova(legacy_std)).unwrap();
    assert_eq!(res_legacy.pairwise_comparisons.len(), res_base.pairwise_comparisons.len());
    assert!(
        res_legacy.tabs.iter().any(|t| t.id == "multiple-comparisons-factor-a")
            && res_legacy.tabs.iter().any(|t| t.id == "multiple-comparisons-factor-b"),
        "legacy leftover control_factor on all-pairs must keep both factors' post-hoc tabs"
    );

    // Explicit `all_pairs_factor: Some(1)` scopes exclusively to factor 1.
    let scoped_std = FactorialAnovaSpec {
        multiplicity: MultiplicitySpec { method: MultiplicityMethod::TukeyHsd, ..MultiplicitySpec::default() },
        comparison_family_mode: FactorialComparisonFamilyMode::Standard,
        control_factor: None,
        all_pairs_factor: Some(1),
        ..FactorialAnovaSpec::default()
    };
    let res_scoped = run_kind(&sheet, AnalysisKind::FactorialAnova(scoped_std)).unwrap();
    assert!(!res_scoped.tabs.iter().any(|t| t.id == "multiple-comparisons-factor-a"));
    assert!(res_scoped.tabs.iter().any(|t| t.id == "multiple-comparisons-factor-b"));
}

/// D1 R oracle (`SC-A2.1`, Greenhouse & Geisser 1959; Maxwell, Delaney & Kelley 2017 Ch. 11–12):
/// verifies `3x2` (`p=1`, `eps_GG=1`, `df_int=2`), `3x4` non-spherical split-plot (`eps_GG`,
/// `df1 adj`, `df2 adj`, `P` matching R 4.x `aov`), and fully repeated + mixed 3-way RM ANOVA
/// tables expose adjusted df and epsilon directly in `"factorial-anova"`.
#[test]
fn sc_a2_1_split_plot_3x2_3x4_and_three_way_gg_adjusted_df_oracle() {
    use curvebook_doc::{
        AnalysisSpec, DataSheet, GroupedTable, RepeatedMeasuresDesign, ResultCell, RmSphericityCorrection, SheetId, SubcolumnMode, TableArchetype,
    };
    use curvebook_stats_anova::run_factorial_anova;

    let cell_num = |c: &ResultCell| match *c {
        ResultCell::Number { value, .. } => Some(value),
        ResultCell::PValue { raw, .. } => Some(raw),
        _ => None,
    };

    // 1. 3x2 split-plot: 3 independent groups (cols) x 2 repeated times (rows), 4 subjects/group.
    let mut g32 = GroupedTable::new(SubcolumnMode::RawReplicates(4), 3, 2).unwrap();
    g32.row_factor_title = String::from("Time");
    g32.column_factor_title = String::from("Group");
    let rows32: [[[f64; 2]; 4]; 3] = [
        [[10.0, 12.0], [11.0, 12.5], [9.5, 11.8], [10.5, 12.2]],
        [[15.0, 17.5], [14.5, 16.8], [16.0, 18.0], [14.8, 17.1]],
        [[20.0, 24.0], [21.0, 25.5], [19.0, 23.2], [20.5, 24.8]],
    ];
    for (c, grp) in rows32.iter().enumerate() {
        g32.data_sets[c].title = format!("G{}", c + 1);
        for (s, pair) in grp.iter().enumerate() {
            for (r, &v) in pair.iter().enumerate() {
                g32.data_sets[c].cells[r][s] = Cell::number(v);
            }
        }
    }
    let sh32 = DataSheet::new(SheetId::new("sp-32"), "SplitPlot3x2", TableArchetype::Grouped(g32)).unwrap();
    let cfg_gg = FactorialAnovaSpec {
        repeated_measures: RepeatedMeasuresDesign::RowFactorMatched,
        sphericity_correction: RmSphericityCorrection::GreenhouseGeisser,
        ..Default::default()
    };
    let rs32 =
        run_factorial_anova(&sh32, &AnalysisSpec::new("an-32", "sp-32", AnalysisKind::FactorialAnova(cfg_gg.clone())).unwrap(), &cfg_gg).unwrap();
    let t32 = tab_by_id(&rs32, "factorial-anova");
    let col_idx = |tab: &curvebook_doc::ResultTab, name: &str| tab.column_headers.iter().position(|h| h == name).unwrap();
    let (c_eps, c_df1, c_df2) = (col_idx(t32, "G-G epsilon"), col_idx(t32, "df1 adj"), col_idx(t32, "df2 adj"));
    // Interaction row: unadj df=2, p=1 => eps_GG=1.0, df1_adj=2.0, df2_adj=9.0.
    let int_idx32 = t32.row_labels.iter().position(|l| l == "Time × Group").unwrap();
    assert_close(cell_num(&t32.rows[int_idx32][1]).unwrap(), 2.0, 1e-12, "3x2 int df");
    assert_close(cell_num(&t32.rows[int_idx32][c_eps]).unwrap(), 1.0, 1e-12, "3x2 int eps_GG");
    assert_close(cell_num(&t32.rows[int_idx32][c_df1]).unwrap(), 2.0, 1e-12, "3x2 int df1_adj");
    assert_close(cell_num(&t32.rows[int_idx32][c_df2]).unwrap(), 9.0, 1e-12, "3x2 int df2_adj");
    // Between-group term leaves epsilon empty.
    let grp_idx32 = t32.row_labels.iter().position(|l| l == "Group").unwrap();
    assert!(matches!(t32.rows[grp_idx32][c_eps], ResultCell::Empty));

    // 2. 3x4 non-spherical split-plot validated against R 4.x `aov` + pooled Helmert covariance.
    let mat34: [[f64; 4]; 12] = [
        [10.0, 11.2, 16.5, 22.0],
        [11.0, 12.1, 14.0, 29.5],
        [9.5, 10.8, 19.2, 18.0],
        [10.5, 11.9, 13.0, 26.0],
        [15.0, 16.1, 21.0, 31.0],
        [14.2, 15.3, 18.5, 36.2],
        [16.1, 17.0, 24.5, 27.8],
        [14.8, 16.0, 19.0, 33.0],
        [20.0, 21.1, 23.0, 42.0],
        [21.5, 22.4, 28.0, 35.0],
        [19.0, 20.2, 22.5, 44.5],
        [20.8, 21.9, 27.0, 37.0],
    ];
    let mut g34 = GroupedTable::new(SubcolumnMode::RawReplicates(4), 3, 4).unwrap();
    g34.row_factor_title = String::from("Time");
    g34.column_factor_title = String::from("Group");
    for g in 0..3 {
        g34.data_sets[g].title = format!("G{}", g + 1);
        for s in 0..4 {
            for r in 0..4 {
                g34.data_sets[g].cells[r][s] = Cell::number(mat34[g * 4 + s][r]);
            }
        }
    }
    let sh34 = DataSheet::new(SheetId::new("sp-34"), "SplitPlot3x4", TableArchetype::Grouped(g34)).unwrap();
    let rs34 =
        run_factorial_anova(&sh34, &AnalysisSpec::new("an-34", "sp-34", AnalysisKind::FactorialAnova(cfg_gg.clone())).unwrap(), &cfg_gg).unwrap();
    let t34 = tab_by_id(&rs34, "factorial-anova");
    let (c_eps34, c_df1_34, c_df2_34) = (col_idx(t34, "G-G epsilon"), col_idx(t34, "df1 adj"), col_idx(t34, "df2 adj"));
    let tm_idx = t34.row_labels.iter().position(|l| l == "Time").unwrap();
    let gt_idx = t34.row_labels.iter().position(|l| l == "Time × Group").unwrap();
    // oracle: R 4.x aov() + pooled within-group Helmert covariance (Greenhouse & Geisser 1959)
    assert_close(cell_num(&t34.rows[tm_idx][c_eps34]).unwrap(), 0.350319135962, 1e-8, "3x4 time eps_GG");
    assert_close(cell_num(&t34.rows[tm_idx][c_df1_34]).unwrap(), 1.0509574079, 1e-8, "3x4 time df1_adj");
    assert_close(cell_num(&t34.rows[tm_idx][c_df2_34]).unwrap(), 9.4586166710, 1e-8, "3x4 time df2_adj");
    assert_close(cell_num(&t34.rows[tm_idx][4]).unwrap(), 6.040232356507e-6, 1e-9, "3x4 time p_GG");
    // oracle: R 4.x aov() + pooled within-group Helmert covariance (Greenhouse & Geisser 1959)
    assert_close(cell_num(&t34.rows[gt_idx][c_eps34]).unwrap(), 0.350319135962, 1e-8, "3x4 g:tm eps_GG");
    assert_close(cell_num(&t34.rows[gt_idx][c_df1_34]).unwrap(), 2.1019148158, 1e-8, "3x4 g:tm df1_adj");
    assert_close(cell_num(&t34.rows[gt_idx][c_df2_34]).unwrap(), 9.4586166710, 1e-8, "3x4 g:tm df2_adj");
    // oracle: R 4.x pf(F, df1_adj, df2_adj, lower.tail=FALSE) (Greenhouse & Geisser 1959)
    assert_close(cell_num(&t34.rows[gt_idx][4]).unwrap(), 3.970060300283e-1, 1e-8, "3x4 g:tm p_GG");

    // 3. Fully repeated and mixed 3-way RM ANOVA expose G-G epsilon + adjusted df directly in factorial-anova.
    let mut g3w = GroupedTable::new(SubcolumnMode::RawReplicates(5), 4, 3).unwrap();
    g3w.three_way_grouping = Some(curvebook_doc::ThreeWayColumnGrouping {
        factor_1_name: String::from("Drug"),
        factor_1_levels: [String::from("D0"), String::from("D1")],
        factor_2_name: String::from("Dose"),
        factor_2_levels: [String::from("Lo"), String::from("Hi")],
    });
    g3w.row_factor_title = String::from("Time");
    for (c, ds) in g3w.data_sets.iter_mut().enumerate().take(4) {
        for (r, row) in ds.cells.iter_mut().enumerate().take(3) {
            for (s, cell) in row.iter_mut().enumerate().take(5) {
                let v = 10.0 + (c as f64) * 3.0 + (r as f64) * 2.0 + (s as f64) * 0.7 + ((c * 5 + r * 3 + s * 2) % 7) as f64 * 0.4;
                *cell = Cell::number(v);
            }
        }
    }
    let sh3w = DataSheet::new(SheetId::new("rm-3w"), "ThreeWayRM", TableArchetype::Grouped(g3w)).unwrap();
    for flags in [[true, true, true], [false, true, true]] {
        let cfg3 = FactorialAnovaSpec {
            three_way: true,
            three_way_rm_factors: Some(flags),
            sphericity_correction: RmSphericityCorrection::GreenhouseGeisser,
            ..Default::default()
        };
        let rs3 =
            run_factorial_anova(&sh3w, &AnalysisSpec::new("an-3w", "rm-3w", AnalysisKind::FactorialAnova(cfg3.clone())).unwrap(), &cfg3).unwrap();
        let tab3 = tab_by_id(&rs3, "factorial-anova");
        let (c_eps3, c_df1_3, _c_df2_3) = (col_idx(tab3, "G-G epsilon"), col_idx(tab3, "df1 adj"), col_idx(tab3, "df2 adj"));
        // Within-subject Time row carries finite epsilon in (0, 1] and df1_adj == eps * df.
        let t_idx = tab3.row_labels.iter().position(|l| l == "Time").unwrap();
        let eps = cell_num(&tab3.rows[t_idx][c_eps3]).unwrap();
        assert!(eps > 0.0 && eps <= 1.0, "flags={flags:?}: eps={eps}");
        assert_close(cell_num(&tab3.rows[t_idx][c_df1_3]).unwrap(), cell_num(&tab3.rows[t_idx][1]).unwrap() * eps, 1e-10, "3w df1_adj");
    }
}

/// Verify KM Holm default (`SPD15`) and `SPD17` planned/estimable/tested separation including an
/// estimate without a valid test (`p_value: NaN`) and expected false positives `m * alpha`.
#[test]
fn spd15_km_holm_default_and_spd17_estimate_without_valid_test() {
    use curvebook_doc::{PValueFormat, SurvivalAnalysisSpec};
    use curvebook_math::ConfidenceLevel;
    use curvebook_stats_core::multiplicity::{PairwiseComparisonDetail, build_multiplicity_tab_with_spec, format_sp8_6_family_footnote};

    let make_surv = |id: &str, k: usize| {
        let mut st = curvebook_doc::SurvivalTable::new(k, 3).unwrap();
        for r in 0..3 {
            st.times[r] = Cell::number((r + 1) as f64);
        }
        for (c, cohort) in st.cohorts.iter_mut().enumerate().take(k) {
            cohort.title = format!("Arm{c}");
            for row in cohort.cells.iter_mut().take(3) {
                row[0] = Cell::number(1.0);
            }
        }
        curvebook_doc::DataSheet::new(id, id, curvebook_doc::TableArchetype::Survival(st)).unwrap()
    };
    let sh2 = make_surv("km-2", 2);
    assert_eq!(SurvivalAnalysisSpec::default_km_multiplicity_method(&sh2, &[], None, &[], false), MultiplicityMethod::None);
    let sh3 = make_surv("km-3", 3);
    assert_eq!(SurvivalAnalysisSpec::default_km_multiplicity_method(&sh3, &[], None, &[], false), MultiplicityMethod::HolmBonferroni);

    let details = vec![
        PairwiseComparisonDetail {
            group_a: 0,
            group_b: 1,
            label_a: String::from("A"),
            label_b: String::from("B"),
            mean_diff: 2.0,
            se_diff: 0.5,
            statistic: 4.0,
            df: 10.0,
            raw_p: 0.0025,
            adjusted_p_or_q: 0.0025,
            is_fdr_q: false,
            ci: Some((0.9, 3.1)),
            significant: true,
            significance_alpha: None,
        },
        PairwiseComparisonDetail {
            group_a: 2,
            group_b: 3,
            label_a: String::from("C"),
            label_b: String::from("D"),
            mean_diff: 1.5,
            se_diff: f64::NAN,
            statistic: f64::NAN,
            df: f64::NAN,
            raw_p: f64::NAN,
            adjusted_p_or_q: f64::NAN,
            is_fdr_q: false,
            ci: None,
            significant: false,
            significance_alpha: None,
        },
    ];
    let spec = MultiplicitySpec { method: MultiplicityMethod::FisherLsd, ..Default::default() };
    let tab = build_multiplicity_tab_with_spec(&details, "SPD17 check", PValueFormat::FourDecimal, ConfidenceLevel::DEFAULT_95, false, Some(&spec));
    assert_eq!(tab.rows.len(), 2);
    assert!(matches!(tab.rows[1][0], curvebook_doc::ResultCell::Number { value, .. } if (value - 1.5).abs() < 1e-12));
    assert!(matches!(tab.rows[1][5], curvebook_doc::ResultCell::Empty));
    let fn_txt = format_sp8_6_family_footnote(&spec, 2, ConfidenceLevel::DEFAULT_95, true, Some(IntervalCoverage::Marginal));
    assert!(fn_txt.contains("m * alpha = 2 * 0.0500 = 0.10"), "{fn_txt}");
}
