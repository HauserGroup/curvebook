//! D1 pinned-R oracle and integration tests for run-blocked experimental comparisons (`SP3.6`;
//! Lew 2007) and singular/boundary mixed-model REML flags across one-way, nested, factorial, and
//! repeated-measures two-way paths (`SP3.7`).

use curvebook_doc::{
    AnalysisKind, Cell, ChecklistStatus, CiBound, ColumnDesignHint, ColumnTable, DataSheet, FactorialAnovaSpec, GroupedTable, NestedAnalysisSpec,
    NestedTable, OneWayAnovaSpec, OneWayMethod, RepeatedMeasuresDesign, ResultCell, SubcolumnMode, TableArchetype,
};
use curvebook_math::ConfidenceLevel;
use curvebook_stats_anova::{RunBlockInput, run_blocked_comparison};
use curvebook_stats_core::error::StatsError;
use curvebook_testkit::oracle::CaseFile;

use crate::common::{run_kind, tab_by_id};

fn load_two_group_oracles() -> CaseFile {
    CaseFile::from_json_str("two_group.json", include_str!("../../../stats/tests/oracles/two_group.json")).expect("load two_group.json")
}

#[test]
fn run_blocked_lew2007_matches_r_oracle_and_surfaces_per_run_contrasts_on_sheet() {
    let oracles = load_two_group_oracles();
    let case = oracles.case("run_blocked_lew2007_6days_3conds").expect("run_blocked oracle case");
    let ctrl = case.input_f64_vec(&oracles.file, "ctrl").expect("ctrl");
    let drug1 = case.input_f64_vec(&oracles.file, "drug1").expect("drug1");
    let drug2 = case.input_f64_vec(&oracles.file, "drug2").expect("drug2");

    // Expand each (day, condition) mean into 3 technical replicates with mean == cell_mean: [m - 0.3, m, m + 0.3].
    let labels = vec![String::from("Control"), String::from("Drug 1"), String::from("Drug 2")];
    let mut runs = Vec::new();
    for i in 0..ctrl.len() {
        runs.push(RunBlockInput {
            run_label: format!("Day {}", i + 1),
            condition_replicates: vec![
                vec![ctrl[i] - 0.3, ctrl[i], ctrl[i] + 0.3],
                vec![drug1[i] - 0.2, drug1[i], drug1[i] + 0.2],
                vec![drug2[i] - 0.4, drug2[i], drug2[i] + 0.4],
            ],
        });
    }
    // Add one incomplete run that must be omitted cleanly and disclosed.
    runs.push(RunBlockInput { run_label: String::from("Day 7 (incomplete)"), condition_replicates: vec![vec![11.0], vec![], vec![15.0]] });

    let res = run_blocked_comparison(&labels, &runs, 0, ConfidenceLevel::DEFAULT_95).expect("run_blocked_comparison");
    assert_eq!(res.n_runs, 6, "technical replicates must not inflate n_runs");
    assert_eq!(res.technical_replicates_total, 54);
    assert_eq!(res.contributing_runs.len(), 6);
    assert_eq!(res.omitted_runs, vec![String::from("Day 7 (incomplete)")]);

    let c1 = &res.contrasts[0];
    let c2 = &res.contrasts[1];
    oracles.assert_case(
        "run_blocked_lew2007_6days_3conds",
        &[
            ("f_treatment", res.anova.f_treatment.into()),
            ("p_treatment", res.anova.p_uncorrected.into()),
            ("diff_drug1", c1.pooled_estimate.into()),
            ("se_block", c1.se_block.into()),
            ("ci_drug1_lo", c1.ci_block.0.into()),
            ("ci_drug1_hi", c1.ci_block.1.into()),
            ("diff_drug2", c2.pooled_estimate.into()),
        ],
    );
    assert_eq!(c1.run_contrasts.len(), 6);
    for (i, (lbl, d)) in c1.run_contrasts.iter().enumerate() {
        assert_eq!(lbl, &format!("Day {}", i + 1));
        assert!((d - (drug1[i] - ctrl[i])).abs() < 1e-12);
    }

    // End-to-end GroupedTable ResultSheet check (rows = Days, cols = Conditions, subcols = 3 technical replicates).
    let mut gt = GroupedTable::new(SubcolumnMode::RawReplicates(3), 3, 7).expect("grouped table");
    gt.data_sets[0].title = String::from("Control");
    gt.data_sets[1].title = String::from("Drug 1");
    gt.data_sets[2].title = String::from("Drug 2");
    for (r, run) in runs.iter().enumerate() {
        gt.row_titles[r] = run.run_label.clone();
        for (c, reps) in run.condition_replicates.iter().enumerate() {
            for (s, &v) in reps.iter().enumerate() {
                gt.data_sets[c].cells[r][s] = Cell::number(v);
            }
        }
    }
    let sheet = DataSheet::new("lew-2007", "Lew 2007", TableArchetype::Grouped(gt)).expect("grouped sheet");
    let rs = run_kind(
        &sheet,
        AnalysisKind::OneWayAnova(OneWayAnovaSpec { method: OneWayMethod::RepeatedMeasures { geisser_greenhouse: false }, ..Default::default() }),
    )
    .expect("run-blocked sheet");

    let ctab = tab_by_id(&rs, "run-blocked-contrasts");
    assert_eq!(ctab.row_labels, vec!["Drug 1 - Control", "Drug 2 - Control"]);
    assert!(ctab.column_headers.iter().any(|h| h == "Pooled within-run diff"));
    assert!(ctab.column_headers.iter().any(|h| h == "Day 1 diff"));
    assert!(ctab.column_headers.iter().any(|h| h == "Day 6 diff"));
    assert!(matches!(
        ctab.rows[0][2],
        ResultCell::ConfidenceInterval { lower: CiBound::Finite(lo), upper: CiBound::Finite(hi) }
            if (lo - c1.ci_block.0).abs() < 1e-10 && (hi - c1.ci_block.1).abs() < 1e-10
    ));
    assert!(ctab.footnotes.iter().any(|f| f.contains("Day 7 (incomplete)") && f.contains("n = 6 independent runs")));

    // Edge cases: < 2 complete runs rejected cleanly.
    let err = run_blocked_comparison(&labels, &runs[..1], 0, ConfidenceLevel::DEFAULT_95).expect_err("1 run rejected");
    assert!(matches!(err, StatsError::InsufficientSampleSize { required: 2, actual: 1, .. }));

    // CB-1258: GroupedTable run-blocked ANOVA honors MultiplicitySpec.control_column,
    // small-sample note (n_runs <= 5), and ignored non-numeric cell notes.
    let mut gt_small = GroupedTable::new(SubcolumnMode::RawReplicates(2), 3, 5).expect("small grouped table");
    gt_small.data_sets[0].title = String::from("Ctrl");
    gt_small.data_sets[1].title = String::from("Ref");
    gt_small.data_sets[2].title = String::from("High");
    for r in 0..4 {
        gt_small.row_titles[r] = format!("Run {}", r + 1);
        for s in 0..2 {
            let jitter = if s == 0 { -0.2 } else { 0.2 };
            gt_small.data_sets[0].cells[r][s] = Cell::number(10.0 + (r as f64) + jitter);
            gt_small.data_sets[1].cells[r][s] = Cell::number(12.0 + (r as f64) + jitter);
            gt_small.data_sets[2].cells[r][s] = Cell::number(16.0 + (r as f64) + jitter);
        }
    }
    // Add an extra incomplete run row containing non-numeric text.
    gt_small.row_titles[4] = String::from("Run 5");
    gt_small.data_sets[0].cells[4][0] = Cell::text("qc-fail");
    let sheet_small = DataSheet::new("rb-cb1258", "RB CB1258", TableArchetype::Grouped(gt_small)).expect("sheet_small");
    let rs_small = run_kind(
        &sheet_small,
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::RepeatedMeasures { geisser_greenhouse: false },
            multiplicity: curvebook_doc::MultiplicitySpec {
                method: curvebook_doc::MultiplicityMethod::HolmBonferroni,
                control_column: Some(1),
                ..Default::default()
            },
            ..Default::default()
        }),
    )
    .expect("run-blocked small sheet");
    let ctab_small = tab_by_id(&rs_small, "run-blocked-contrasts");
    assert_eq!(ctab_small.row_labels, vec!["Ctrl - Ref", "High - Ref"]);
    assert!(
        rs_small.checklist.iter().any(|c| c.assumption == "Small-sample note (n <= 5)" && c.diagnostic_metric.as_deref() == Some("min n = 4 (runs)")),
        "expected small-sample checklist note for 4 runs: {:?}",
        rs_small.checklist
    );
    assert!(
        rs_small
            .checklist
            .iter()
            .any(|c| c.assumption == "Numeric input validation" && c.diagnostic_metric.as_deref() == Some("1 non-numeric cell(s) ignored")),
        "expected ignored non-numeric checklist note: {:?}",
        rs_small.checklist
    );
}

#[test]
fn singular_boundary_reml_fits_flagged_across_one_way_nested_and_factorial_paths() {
    // 1. One-way RM REML with zero subject variance (each subject has identical mean across conditions).
    let mut col = ColumnTable::new(ColumnDesignHint::PairedRepeatedMeasures, 3, 4).expect("col");
    for c in 0..3 {
        col.data_sets[c].title = format!("C{}", c + 1);
    }
    let vals = [[10.0, 20.0, 30.0], [12.0, 18.0, 30.0], [8.0, 22.0, 30.0], [10.0, 20.0, 30.0]];
    for (r, row) in vals.iter().enumerate() {
        for (c, &v) in row.iter().enumerate() {
            col.data_sets[c].cells[r][0] = Cell::number(v);
        }
    }
    let sh_ow = DataSheet::new("rm-sing", "RM singular", TableArchetype::Column(col)).expect("sh_ow");
    let rs_ow = run_kind(
        &sh_ow,
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            mixed_effects_reml: true,
            ..OneWayAnovaSpec::for_method(OneWayMethod::RepeatedMeasures { geisser_greenhouse: false })
        }),
    )
    .expect("one-way rm reml");
    let ow_flag = rs_ow.checklist.iter().find(|c| c.assumption == "REML convergence and variance boundaries").expect("one-way REML boundary item");
    assert_eq!(ow_flag.status, ChecklistStatus::Warn, "singular one-way REML must warn");
    assert!(ow_flag.explanation.contains("Singular mixed-model fit") && ow_flag.explanation.contains("without automatic simplification"));

    // 2. Nested REML with identical subcluster means (sigma^2_subclusters == 0 -> singular boundary).
    let mut nt = NestedTable::new(2, 3, 4).expect("nested");
    nt.groups[0].title = String::from("Ctrl");
    nt.groups[1].title = String::from("Drug");
    for s in 0..3 {
        for (r, &v) in [9.0, 10.0, 11.0, 10.0].iter().enumerate() {
            nt.groups[0].cells[r][s] = Cell::number(v);
            nt.groups[1].cells[r][s] = Cell::number(v + 5.0);
        }
    }
    let sh_nt = DataSheet::new("nt-sing", "Nested singular", TableArchetype::Nested(nt)).expect("sh_nt");
    let rs_nt = run_kind(&sh_nt, AnalysisKind::NestedComparison(NestedAnalysisSpec::default())).expect("nested reml");
    let nt_flag = rs_nt.checklist.iter().find(|c| c.assumption == "REML convergence and variance boundaries").expect("nested REML boundary item");
    assert_eq!(nt_flag.status, ChecklistStatus::Warn, "singular nested REML must warn");
    assert!(nt_flag.explanation.contains("Singular mixed-model fit"));

    // 3. Factorial / RM two-way REML (multi-VC BothFactorsMatched + random-intercept ColumnFactorMatched) with zero subject variance.
    let mut gt = GroupedTable::new(SubcolumnMode::RawReplicates(3), 2, 2).expect("2x2x3");
    gt.row_titles = vec![String::from("R1"), String::from("R2")];
    gt.data_sets[0].title = String::from("C1");
    gt.data_sets[1].title = String::from("C2");
    for s in 0..3 {
        let jitter = match s {
            0 => -1.0,
            1 => 0.0,
            _ => 1.0,
        };
        // Opposite sign jitter across cells gives zero subject-mean variance while keeping non-zero residual variance.
        gt.data_sets[0].cells[0][s] = Cell::number(10.0 + jitter);
        gt.data_sets[1].cells[0][s] = Cell::number(15.0 - jitter);
        gt.data_sets[0].cells[1][s] = Cell::number(20.0 - jitter);
        gt.data_sets[1].cells[1][s] = Cell::number(25.0 + jitter);
    }
    let sh_fac = DataSheet::new("fac-sing", "Fac singular", TableArchetype::Grouped(gt)).expect("sh_fac");
    for rm in [RepeatedMeasuresDesign::ColumnFactorMatched, RepeatedMeasuresDesign::BothFactorsMatched] {
        let rs_fac = run_kind(
            &sh_fac,
            AnalysisKind::FactorialAnova(FactorialAnovaSpec { repeated_measures: rm, mixed_effects_reml: true, ..Default::default() }),
        )
        .expect("factorial reml");
        let fac_flag =
            rs_fac.checklist.iter().find(|c| c.assumption == "REML convergence and variance boundaries").expect("factorial REML boundary item");
        assert_eq!(fac_flag.status, ChecklistStatus::Warn, "singular factorial REML ({rm:?}) must warn");
        assert!(fac_flag.explanation.contains("Singular mixed-model fit"), "missing singular wording for {rm:?}: {}", fac_flag.explanation);
    }
}
