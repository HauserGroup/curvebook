//! Welch-first default and single-omnibus `WelchAnova` / `LognormalWelch` tests (`R33.10`, `SP4.2`).

use curvebook_doc::{AnalysisKind, MultiplicityMethod, MultiplicitySpec, OneWayAnovaSpec, OneWayMethod, TwoGroupMethod, TwoGroupSpec};
use curvebook_stats_anova::unequal_variance_one_way_anova;

use crate::common::{assert_close, col_sheet, group_input_slice, run_kind, scalar, tab_by_id};

#[test]
fn unpaired_defaults_select_welch_t_and_welch_anova() {
    assert_eq!(TwoGroupSpec::default().method, TwoGroupMethod::WelchT);
    assert_eq!(OneWayAnovaSpec::default().method, OneWayMethod::WelchAnova);
}

#[test]
fn welch_anova_emits_single_primary_omnibus_p_without_competing_brown_forsythe() {
    let g1 = [10.0, 12.0, 11.0, 13.0, 9.0];
    let g2 = [20.0, 28.0, 16.0, 32.0, 24.0];
    let g3 = [35.0, 36.0, 34.5, 35.5, 36.5];
    let sh = col_sheet("welch-single", &[("G1", &g1), ("G2", &g2), ("G3", &g3)]);

    let res = run_kind(
        &sh,
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::WelchAnova,
            compute_effect_sizes: true,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::GamesHowell, ..Default::default() },
            ..Default::default()
        }),
    )
    .unwrap();

    // Single primary omnibus table with exactly one Welch row (no competing Brown-Forsythe omnibus row).
    let tab = tab_by_id(&res, "welch-anova");
    assert_eq!(tab.row_labels, vec!["Welch's ANOVA"]);
    assert!(res.lookup_scalar("Brown-Forsythe F*", None).is_none());
    assert!(res.lookup_scalar("Brown-Forsythe P value", None).is_none());

    // Matches direct unequal_variance_one_way_anova Welch W / P oracle.
    let inputs = [group_input_slice(0, "G1", &g1), group_input_slice(1, "G2", &g2), group_input_slice(2, "G3", &g3)];
    let uv = unequal_variance_one_way_anova(&inputs).unwrap();
    assert_close(scalar(&res, "Welch W"), uv.welch_w, 1e-12, "Welch W");
    assert_close(scalar(&res, "Welch P value"), uv.welch_p, 1e-12, "Welch P");
    assert_close(scalar(&res, "P value"), uv.welch_p, 1e-12, "Primary P matches Welch P");
    // SP1.1 / SPD7: Welch omits un-intervaled omnibus eta^2 / omega^2 and documents why.
    assert!(res.tabs.iter().all(|t| t.id != "effect-sizes"), "Welch must omit un-intervaled effect-sizes tab");
    assert!(res.lookup_scalar("Eta squared", None).is_none());
    assert!(res.lookup_scalar("Omega squared", None).is_none());
    assert!(
        tab.footnotes.iter().any(|f| f.contains("equal-variance noncentral-F") && f.contains("Games-Howell")),
        "Welch omnibus tab must note why omnibus eta^2/omega^2 are omitted: {:?}",
        tab.footnotes
    );
}

#[test]
fn lognormal_welch_emits_single_omnibus_p_and_geometric_means() {
    let g1 = [1.5, 2.0, 2.5, 3.0, 2.2];
    let g2 = [8.0, 12.0, 15.0, 9.5, 11.0];
    let g3 = [30.0, 45.0, 25.0, 50.0, 38.0];
    let sh = col_sheet("ln-welch", &[("G1", &g1), ("G2", &g2), ("G3", &g3)]);

    let res = run_kind(
        &sh,
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::LognormalWelch,
            compute_effect_sizes: true,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::GamesHowell, ..Default::default() },
            ..Default::default()
        }),
    )
    .unwrap();

    let tab = tab_by_id(&res, "welch-anova");
    assert_eq!(tab.title, "Lognormal Welch's ANOVA");
    assert_eq!(tab.row_labels, vec!["Welch's ANOVA"]);
    assert!(res.lookup_scalar("Brown-Forsythe P value", None).is_none());

    let ln1: Vec<f64> = g1.iter().map(|v| v.ln()).collect();
    let ln2: Vec<f64> = g2.iter().map(|v| v.ln()).collect();
    let ln3: Vec<f64> = g3.iter().map(|v| v.ln()).collect();
    let inputs = [group_input_slice(0, "G1", &ln1), group_input_slice(1, "G2", &ln2), group_input_slice(2, "G3", &ln3)];
    let uv = unequal_variance_one_way_anova(&inputs).unwrap();
    assert_close(scalar(&res, "Welch W"), uv.welch_w, 1e-12, "Lognormal Welch W");
    assert_close(scalar(&res, "Welch P value"), uv.welch_p, 1e-12, "Lognormal Welch P");
    assert_eq!(tab_by_id(&res, "group-geometric-means").rows.len(), 3);
    assert!(res.tabs.iter().all(|t| t.id != "effect-sizes"), "Lognormal Welch must omit un-intervaled effect-sizes tab");
    assert!(res.lookup_scalar("Eta squared", None).is_none());
    assert!(res.lookup_scalar("Omega squared", None).is_none());
    assert!(
        tab.footnotes.iter().any(|f| f.contains("equal-variance noncentral-F") && f.contains("geometric mean ratios")),
        "Lognormal Welch tab must explain why omnibus eta^2/omega^2 are omitted: {:?}",
        tab.footnotes
    );

    // Holm-Welch names Holm-Welch (not Games-Howell) in the omission footnote.
    let res_holm = run_kind(
        &sh,
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::WelchAnova,
            compute_effect_sizes: true,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::HolmBonferroni, ..Default::default() },
            ..Default::default()
        }),
    )
    .unwrap();
    let holm_notes = tab_by_id(&res_holm, "welch-anova").footnotes.join(" ");
    assert!(holm_notes.contains("Holm-Welch") && !holm_notes.contains("Games-Howell"), "holm_notes={holm_notes}");
}

#[test]
fn one_way_and_factorial_zero_variance_group_detector_and_welch_group_error() {
    use curvebook_doc::{Cell, ChecklistStatus, DataSheet, FactorialAnovaSpec, GroupedTable, SubcolumnMode, TableArchetype};
    use curvebook_stats_core::error::StatsError;

    // 1. Pooled OrdinaryAnova with constant Control = 100 succeeds and emits Warn naming Control & 100.
    let sh_norm = col_sheet(
        "ow-zv-100",
        &[("Control", &[100.0, 100.0, 100.0, 100.0]), ("Low", &[110.0, 115.0, 112.0, 118.0]), ("High", &[140.0, 146.0, 142.0, 148.0])],
    );
    let rs_ord = run_kind(&sh_norm, AnalysisKind::OneWayAnova(OneWayAnovaSpec::for_method(OneWayMethod::OrdinaryAnova))).unwrap();
    let zv = rs_ord.checklist.iter().find(|c| c.assumption == "Zero-variance group").expect("expected Zero-variance group warning");
    assert_eq!(zv.status, ChecklistStatus::Warn);
    assert!(zv.explanation.contains("Control") && zv.explanation.contains("100"), "expl={}", zv.explanation);
    assert!(!zv.explanation.to_ascii_lowercase().contains("one-sample"), "must never suggest one-sample test: {}", zv.explanation);

    // 2. Pooled OrdinaryAnova with constant 0.1 detects zero variance without floating-point dust.
    let sh_01 = col_sheet("ow-zv-01", &[("Flat01", &[0.1, 0.1, 0.1, 0.1]), ("B", &[0.2, 0.3, 0.25, 0.35]), ("C", &[0.5, 0.6, 0.55, 0.65])]);
    let rs_01 = run_kind(&sh_01, AnalysisKind::OneWayAnova(OneWayAnovaSpec::for_method(OneWayMethod::OrdinaryAnova))).unwrap();
    let zv_01 = rs_01.checklist.iter().find(|c| c.assumption == "Zero-variance group").expect("expected 0.1 zero-variance warning");
    assert!(zv_01.explanation.contains("Flat01") && zv_01.explanation.contains("0.1"), "expl={}", zv_01.explanation);

    // 3. WelchAnova on the same table fails with ZeroVarianceGroups naming "Control".
    let err = run_kind(&sh_norm, AnalysisKind::OneWayAnova(OneWayAnovaSpec::default())).expect_err("Welch must fail when a group has zero variance");
    match err {
        StatsError::ZeroVarianceGroups { ref groups, .. } => {
            assert_eq!(groups, &vec![String::from("Control")]);
            assert!(err.to_string().contains("Control"), "err={err}");
        }
        other => panic!("expected ZeroVarianceGroups, got {other:?}"),
    }

    // 4. Negative: varying groups emit no Zero-variance group warning.
    let sh_ok = col_sheet(
        "ow-zv-ok",
        &[("Control", &[99.0, 100.5, 101.0, 99.5]), ("Low", &[110.0, 115.0, 112.0, 118.0]), ("High", &[140.0, 146.0, 142.0, 148.0])],
    );
    let rs_ok = run_kind(&sh_ok, AnalysisKind::OneWayAnova(OneWayAnovaSpec::default())).unwrap();
    assert!(rs_ok.checklist.iter().all(|c| c.assumption != "Zero-variance group"));

    // 5. Factorial 2x2 ANOVA with one zero-variance cell (Control / Day 1 = [1.0; 3]) warns with cell name & constant 1.
    let mut gt = GroupedTable::new(SubcolumnMode::RawReplicates(3), 2, 2).unwrap();
    gt.row_titles = vec![String::from("Day 1"), String::from("Day 2")];
    gt.data_sets[0].title = String::from("Control");
    gt.data_sets[1].title = String::from("Treated");
    let cell_data = [([1.0, 1.0, 1.0], [1.4, 1.8, 1.6]), ([1.1, 0.9, 1.05], [2.0, 2.3, 2.15])];
    for r in 0..2 {
        for s in 0..3 {
            gt.data_sets[0].cells[r][s] = Cell::number(cell_data[r].0[s]);
            gt.data_sets[1].cells[r][s] = Cell::number(cell_data[r].1[s]);
        }
    }
    let sh_fac = DataSheet::new("fac-zv", "fac-zv", TableArchetype::Grouped(gt)).unwrap();
    let rs_fac = run_kind(&sh_fac, AnalysisKind::FactorialAnova(FactorialAnovaSpec::default())).unwrap();
    let zv_fac = rs_fac.checklist.iter().find(|c| c.assumption == "Zero-variance group").expect("expected factorial zero-variance warning");
    assert_eq!(zv_fac.status, ChecklistStatus::Warn);
    assert!(zv_fac.explanation.contains("Day 1 / Control") && zv_fac.explanation.contains('1'), "expl={}", zv_fac.explanation);
}

#[test]
fn nested_direction_reversal_and_one_way_reference_group_refusal() {
    use curvebook_doc::{CiBound, DataSheet, DifferenceDirection, NestedAnalysisSpec, NestedTable, ResultCell, StableGroupRef, TableArchetype};
    use curvebook_stats_core::error::StatsError;

    let ci_bounds = |cell: &ResultCell| -> (f64, f64) {
        match cell {
            ResultCell::ConfidenceInterval { lower: CiBound::Finite(lo), upper: CiBound::Finite(hi) } => (*lo, *hi),
            other => panic!("expected finite CI, got {other:?}"),
        }
    };

    // 1. Nested two-group t-test direction reversal & double-reversal identity.
    let mut nt = NestedTable::new(2, 3, 2).unwrap();
    nt.groups[0].title = String::from("Alpha");
    nt.groups[1].title = String::from("Beta");
    let data = [[&[1.0, 1.2], &[2.0, 2.2], &[1.5, 1.7]], [&[5.0, 5.2], &[6.0, 6.2], &[5.5, 5.7]]];
    for g in 0..2 {
        for b in 0..3 {
            for r in 0..2 {
                nt.groups[g].cells[r][b] = curvebook_doc::Cell::number(data[g][b][r]);
            }
        }
    }
    let nested_sh = DataSheet::new("nt-dir", "nt-dir", TableArchetype::Nested(nt)).unwrap();
    let run_nt = |dir: Option<DifferenceDirection>| {
        run_kind(
            &nested_sh,
            AnalysisKind::NestedComparison(NestedAnalysisSpec { two_group_t_test: true, difference_direction: dir, ..Default::default() }),
        )
        .unwrap()
    };
    let nt_def = run_nt(None);
    let nt_ab = run_nt(Some(DifferenceDirection::FirstMinusSecond));
    let nt_ba = run_nt(Some(DifferenceDirection::SecondMinusFirst));
    let nt_rev2 = run_nt(Some(DifferenceDirection::SecondMinusFirst.flipped()));

    assert_close(scalar(&nt_def, "Mean difference"), scalar(&nt_ab, "Mean difference"), 1e-12, "legacy matches A-B");
    assert_close(scalar(&nt_ab, "Mean difference"), -scalar(&nt_ba, "Mean difference"), 1e-12, "reversed mean diff");
    assert_close(scalar(&nt_ab, "Nested t"), -scalar(&nt_ba, "Nested t"), 1e-12, "reversed nested t");
    assert_close(scalar(&nt_ab, "Mean difference"), scalar(&nt_rev2, "Mean difference"), 1e-12, "double-reversed mean diff");
    let (lo_ab, hi_ab) = ci_bounds(&tab_by_id(&nt_ab, "nested-t-summary").rows[0][5]);
    let (lo_ba, hi_ba) = ci_bounds(&tab_by_id(&nt_ba, "nested-t-summary").rows[0][5]);
    assert_close(lo_ba, -hi_ab, 1e-12, "reversed CI lower");
    assert_close(hi_ba, -lo_ab, 1e-12, "reversed CI upper");
    assert_eq!(tab_by_id(&nt_ab, "nested-t-summary").row_labels[0], "Alpha - Beta");
    assert_eq!(tab_by_id(&nt_ba, "nested-t-summary").row_labels[0], "Beta - Alpha");

    // 2. One-way ANOVA explicit `reference_group` overrides control arm; missing target fails with typed error.
    let ow_sh = col_sheet("ow-ref", &[("Ctrl", &[10.0, 11.0, 9.5, 10.5]), ("Low", &[14.0, 15.0, 13.5, 14.5]), ("High", &[20.0, 21.0, 19.5, 20.5])]);
    let res_ref = run_kind(
        &ow_sh,
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::OrdinaryAnova,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::Dunnett { control_column: 0 }, ..Default::default() },
            reference_group: Some(StableGroupRef::Level { label: String::from("High") }),
            ..Default::default()
        }),
    )
    .unwrap();
    assert!(
        res_ref.pairwise_comparisons.iter().all(|p| p.label_b == "High"),
        "expected all Dunnett pairs vs High: {:?}",
        res_ref.pairwise_comparisons
    );

    let err_col = run_kind(
        &ow_sh,
        AnalysisKind::OneWayAnova(OneWayAnovaSpec { reference_group: Some(StableGroupRef::Column { index: 99 }), ..Default::default() }),
    )
    .unwrap_err();
    assert!(matches!(err_col, StatsError::MissingColumn { index: 99 }), "unexpected error: {err_col:?}");

    let err_lvl = run_kind(
        &ow_sh,
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            reference_group: Some(StableGroupRef::Level { label: String::from("DeletedArm") }),
            ..Default::default()
        }),
    )
    .unwrap_err();
    assert!(matches!(err_lvl, StatsError::ReferenceLevelWithoutData { ref level } if level == "DeletedArm"), "unexpected error: {err_lvl:?}");
}
