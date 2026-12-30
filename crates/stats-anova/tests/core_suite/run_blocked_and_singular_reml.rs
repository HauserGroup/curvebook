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
    for (c, ds) in col.data_sets.iter_mut().enumerate() {
        ds.title = format!("C{}", c + 1);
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

#[test]
fn run_blocked_observation_accounting_separates_cell_exclusions_from_omitted_runs() {
    // 5 runs x 2 conditions x 3 technical replicates:
    // - Run 1..3: complete, with 1 of 3 technical replicates excluded in Run 1 -> NOT an omitted run!
    // - Run 4: all 3 replicates excluded in Cond B -> 1 omitted_excluded run (+3 excluded_cells)
    // - Run 5: non-numeric text in Cond B -> 1 omitted_non_numeric run
    // - Run 6: blank Cond B -> 1 omitted_missing run
    let mut gt = GroupedTable::new(SubcolumnMode::RawReplicates(3), 2, 6).expect("6x2x3");
    gt.row_titles = (1..=6).map(|r| format!("Day {r}")).collect();
    gt.data_sets[0].title = String::from("Ctrl");
    gt.data_sets[1].title = String::from("Drug");
    for r in 0..3 {
        let base = 10.0 + 2.0 * r as f64;
        for s in 0..3 {
            gt.data_sets[0].cells[r][s] = Cell::number(base + 0.1 * s as f64);
            gt.data_sets[1].cells[r][s] = Cell::number(base + 4.0 + 0.1 * s as f64);
        }
    }
    // Exclude 1 of 3 technical replicates in an analyzed run (Day 1, Ctrl).
    gt.data_sets[0].cells[0][2].excluded = true;

    // Day 4: Ctrl has active numbers, Drug has all 3 replicates excluded -> omitted_excluded = 1.
    for s in 0..3 {
        gt.data_sets[0].cells[3][s] = Cell::number(20.0 + s as f64);
        let mut c = Cell::number(25.0 + s as f64);
        c.excluded = true;
        gt.data_sets[1].cells[3][s] = c;
    }

    // Day 5: Ctrl has active numbers, Drug has non-numeric text -> omitted_non_numeric = 1.
    for (s, cell) in gt.data_sets[0].cells[4].iter_mut().enumerate() {
        *cell = Cell::number(21.0 + s as f64);
    }
    gt.data_sets[1].cells[4][0] = Cell::text("ND");

    // Day 6: Ctrl has active numbers, Drug is blank -> omitted_missing = 1.
    for (s, cell) in gt.data_sets[0].cells[5].iter_mut().enumerate() {
        *cell = Cell::number(22.0 + s as f64);
    }

    let sh = DataSheet::new("rb-acct", "RB accounting", TableArchetype::Grouped(gt)).expect("sh");
    let spec = AnalysisKind::OneWayAnova(OneWayAnovaSpec {
        method: OneWayMethod::RepeatedMeasures { geisser_greenhouse: false },
        ..OneWayAnovaSpec::default()
    });
    let rs = run_kind(&sh, spec).expect("run blocked");
    let acct = rs.observation_accounting.as_ref().expect("observation accounting");
    assert_eq!(acct.analyzed, 3, "3 complete runs analyzed");
    assert_eq!(acct.omitted_excluded, 1, "exactly 1 run omitted due to exclusions");
    assert_eq!(acct.omitted_non_numeric, 1, "exactly 1 run omitted due to non-numeric cells");
    assert_eq!(acct.omitted_missing, 1, "exactly 1 run omitted due to blank condition");
    assert_eq!(acct.rows_omitted(), 3, "rows_omitted must equal 3 omitted runs, not cell counts");
    assert_eq!(acct.excluded_cells, 4, "1 cell in Day 1 + 3 cells in Day 4 = 4 excluded cells");
    assert_eq!(acct.ignored_non_numeric_cells, 1, "1 non-numeric cell in Day 5");
}

#[test]
fn checklist_formats_small_variance_components_and_tiny_p_values_adaptively() {
    use curvebook_doc::{ColumnDesignHint, ColumnTable, ResidualCovariance};

    // 1. Small-scale (1e-6 -> sigma^2 ~ 1e-12) random-intercept, unstructured, and AR(1) REML.
    let s = 1e-6_f64;
    let mut ct = ColumnTable::new(ColumnDesignHint::default(), 3, 6).expect("ct");
    ct.data_sets[0].title = String::from("T1");
    ct.data_sets[1].title = String::from("T2");
    ct.data_sets[2].title = String::from("T3");
    let rows: [[f64; 3]; 6] =
        [[10.0, 12.1, 15.0], [14.0, 16.3, 18.8], [18.0, 19.8, 23.2], [22.0, 24.4, 27.1], [26.0, 27.9, 31.3], [30.0, 32.2, 35.1]];
    for (r, row) in rows.iter().enumerate() {
        for (c, &v) in row.iter().enumerate() {
            ct.data_sets[c].cells[r][0] = Cell::number(v * s);
        }
    }
    // Missing one cell forces REML path for CompoundSymmetry too.
    ct.data_sets[2].cells[5][0] = Cell::empty();
    let sh = DataSheet::new("reml-small-scale", "Small scale REML", TableArchetype::Column(ct)).expect("sh");

    let rs_cs = run_kind(
        &sh,
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            residual_covariance: ResidualCovariance::CompoundSymmetry,
            ..OneWayAnovaSpec::for_method(OneWayMethod::RepeatedMeasures { geisser_greenhouse: false })
        }),
    )
    .expect("CS REML");
    let cs_metric = rs_cs
        .checklist
        .iter()
        .find(|c| c.assumption == "REML convergence and variance boundaries")
        .and_then(|c| c.diagnostic_metric.as_deref())
        .expect("CS metric");
    assert!(!cs_metric.contains("0.000000"), "small variance collapsed to 0.000000: {cs_metric}");
    assert!(cs_metric.contains("e-"), "expected scientific notation for 1e-12 variance: {cs_metric}");

    let rs_un = run_kind(
        &sh,
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            residual_covariance: ResidualCovariance::Unstructured,
            ..OneWayAnovaSpec::for_method(OneWayMethod::RepeatedMeasures { geisser_greenhouse: false })
        }),
    )
    .expect("Unstructured REML");
    let un_metric = rs_un
        .checklist
        .iter()
        .find(|c| c.assumption == "Unstructured covariance REML")
        .and_then(|c| c.diagnostic_metric.as_deref())
        .expect("Unstructured metric");
    assert!(!un_metric.contains("mean diag var = 0.0000"), "small mean diag var collapsed: {un_metric}");

    let rs_ar = run_kind(
        &sh,
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            residual_covariance: ResidualCovariance::Ar1,
            ..OneWayAnovaSpec::for_method(OneWayMethod::RepeatedMeasures { geisser_greenhouse: false })
        }),
    )
    .expect("AR1 REML");
    let ar_metric =
        rs_ar.checklist.iter().find(|c| c.assumption == "AR(1) covariance REML").and_then(|c| c.diagnostic_metric.as_deref()).expect("AR1 metric");
    assert!(!ar_metric.contains("sigma^2 = 0.0000"), "small AR(1) sigma^2 collapsed: {ar_metric}");

    // 2. Strongly non-normal / heteroscedastic one-way groups produce `< 0.0001` (never `= 0.0000`).
    let mut ct_p = ColumnTable::new(ColumnDesignHint::default(), 2, 20).expect("ct_p");
    ct_p.data_sets[0].title = String::from("Tight");
    ct_p.data_sets[1].title = String::from("WideSkew");
    for r in 0..20 {
        ct_p.data_sets[0].cells[r][0] = Cell::number(1.0 + 0.001 * (r as f64));
        let v2 = if r < 18 { 1.0 } else { 1000.0 * ((r - 16) as f64) };
        ct_p.data_sets[1].cells[r][0] = Cell::number(v2);
    }
    let sh_p = DataSheet::new("ow-tiny-p", "Tiny P checklist", TableArchetype::Column(ct_p)).expect("sh_p");
    let rs_ow = run_kind(&sh_p, AnalysisKind::OneWayAnova(OneWayAnovaSpec::for_method(OneWayMethod::OrdinaryAnova))).expect("one-way");
    let sw_metric = rs_ow
        .checklist
        .iter()
        .find(|c| c.assumption == "Group normality (Shapiro-Wilk)")
        .and_then(|c| c.diagnostic_metric.as_deref())
        .expect("SW metric");
    assert!(sw_metric.contains("p < 0.0001"), "expected `p < 0.0001` floor for tiny Shapiro-Wilk p: {sw_metric}");
    assert!(!sw_metric.contains("= <") && !sw_metric.contains("=<"), "must not emit `= <` on sub-1e-4 checklist metric: {sw_metric}");
    assert!(!sw_metric.contains("0.0000"), "must not collapse tiny p to 0.0000: {sw_metric}");
    for item in &rs_ow.checklist {
        if let Some(m) = item.diagnostic_metric.as_deref() {
            assert!(!m.contains("= <") && !m.contains("=<"), "malformed `= <` in checklist metric: {m}");
        }
    }
}

#[test]
fn nested_anova_small_sample_checklist_counts_biological_units_not_technical_replicates() {
    use curvebook_doc::{NestedAnalysisSpec, NestedTable};
    use curvebook_stats_core::assumptions::SMALL_SAMPLE_NOTE_TITLE;

    // Case A: 2 biological units per group, 8 technical replicates per biological unit -> must warn n = 2 biological units.
    let mut nt_few_bio = NestedTable::new(2, 2, 8).expect("nt_few_bio");
    for (g, grp) in nt_few_bio.groups.iter_mut().enumerate() {
        for (r, row) in grp.cells.iter_mut().enumerate() {
            for (b, cell) in row.iter_mut().enumerate() {
                *cell = Cell::number(10.0 + (g as f64) * 4.0 + (b as f64) * 0.8 + (r as f64) * 0.05);
            }
        }
    }
    let sh_few = DataSheet::new("nested-few-bio", "Few bio units", TableArchetype::Nested(nt_few_bio)).unwrap();
    let rs_few = run_kind(&sh_few, AnalysisKind::NestedComparison(NestedAnalysisSpec::default())).unwrap();
    let note_few = rs_few
        .checklist
        .iter()
        .find(|c| c.assumption == SMALL_SAMPLE_NOTE_TITLE)
        .expect("2 biological units per group must trigger small-sample note despite 8 technical replicates");
    let metric_few = note_few.diagnostic_metric.as_deref().unwrap_or("");
    assert_eq!(metric_few, "min n = 2 (biological units per group)", "unexpected metric: {metric_few}");

    // Case B: 6 biological units per group, 2 technical replicates per biological unit -> must NOT warn small sample size.
    let mut nt_many_bio = NestedTable::new(2, 6, 2).expect("nt_many_bio");
    for (g, grp) in nt_many_bio.groups.iter_mut().enumerate() {
        for (r, row) in grp.cells.iter_mut().enumerate() {
            for (b, cell) in row.iter_mut().enumerate() {
                *cell = Cell::number(10.0 + (g as f64) * 4.0 + (b as f64) * 0.6 + (r as f64) * 0.1);
            }
        }
    }
    let sh_many = DataSheet::new("nested-many-bio", "Many bio units", TableArchetype::Nested(nt_many_bio)).unwrap();
    let rs_many = run_kind(&sh_many, AnalysisKind::NestedComparison(NestedAnalysisSpec::default())).unwrap();
    assert!(
        rs_many.checklist.iter().all(|c| c.assumption != SMALL_SAMPLE_NOTE_TITLE),
        "6 biological units per group must not emit small-sample note (even with 2 technical replicates)"
    );
}

#[test]
fn run_blocked_emits_sphericity_footnote_and_honors_multiplicity_method() {
    use curvebook_doc::{MultiplicityMethod, MultiplicitySpec, RmSphericityCorrection};

    let mut g = GroupedTable::new(SubcolumnMode::RawReplicates(2), 4, 4).unwrap();
    g.row_titles = vec![String::from("Run1"), String::from("Run2"), String::from("Run3"), String::from("Run4")];
    for (c, name) in ["Ctrl", "T1", "T2", "T3"].iter().enumerate() {
        g.data_sets[c].title = (*name).to_owned();
    }
    let means = [[10.0, 12.1, 13.8, 16.0], [12.0, 14.3, 15.2, 18.4], [9.0, 11.4, 12.9, 15.1], [11.0, 13.0, 14.7, 17.5]];
    for (r, row) in means.iter().enumerate() {
        for (c, &m) in row.iter().enumerate() {
            g.data_sets[c].cells[r][0] = Cell::number(m - 0.15);
            g.data_sets[c].cells[r][1] = Cell::number(m + 0.15);
        }
    }
    let sh = DataSheet::new("rb-mult", "Run Blocked Mult", TableArchetype::Grouped(g)).unwrap();

    let run_with = |method: MultiplicityMethod| {
        run_kind(
            &sh,
            AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                method: OneWayMethod::RepeatedMeasures { geisser_greenhouse: false },
                sphericity_correction: Some(RmSphericityCorrection::GreenhouseGeisser),
                multiplicity: MultiplicitySpec { method, ..MultiplicitySpec::default() },
                ..OneWayAnovaSpec::for_method(OneWayMethod::RepeatedMeasures { geisser_greenhouse: false })
            }),
        )
        .unwrap()
    };

    let rs_none = run_with(MultiplicityMethod::None);
    let rm_tab = tab_by_id(&rs_none, "rm-one-way-anova");
    assert!(
        rm_tab.footnotes.iter().any(|f| f.contains("Geisser-Greenhouse") && f.contains("epsilon_GG")),
        "expected GG sphericity footnote on run-blocked rm-one-way-anova: {:?}",
        rm_tab.footnotes
    );

    let tab_none = tab_by_id(&rs_none, "run-blocked-contrasts");
    assert!(tab_none.column_headers.iter().any(|h| h == "P value (unadjusted)"), "headers={:?}", tab_none.column_headers);

    let rs_bonf = run_with(MultiplicityMethod::Bonferroni);
    let tab_bonf = tab_by_id(&rs_bonf, "run-blocked-contrasts");
    assert!(tab_bonf.column_headers.iter().any(|h| h == "Adjusted P"), "headers={:?}", tab_bonf.column_headers);
    let holm = run_with(MultiplicityMethod::HolmSidak);
    let holm_notes = tab_by_id(&holm, "run-blocked-contrasts").footnotes.join(" ");
    assert!(holm_notes.contains(MultiplicityMethod::HolmSidak.display_name()) && !holm_notes.contains("HolmSidak"), "{holm_notes}");

    let rs_dun = run_with(MultiplicityMethod::Dunnett { control_column: 0 });
    let tab_dun = tab_by_id(&rs_dun, "run-blocked-contrasts");

    let extract_p = |tab: &curvebook_doc::ResultTab| -> Vec<f64> {
        let p_col =
            tab.column_headers.iter().position(|h| h.contains("P value") || h.contains("Adjusted P") || h.contains("FDR q")).expect("P column");
        tab.rows
            .iter()
            .map(|r| match &r[p_col] {
                ResultCell::PValue { raw, .. } => *raw,
                ResultCell::Number { value, .. } => *value,
                other => panic!("unexpected P cell: {other:?}"),
            })
            .collect()
    };
    let p_none = extract_p(tab_none);
    let p_bonf = extract_p(tab_bonf);
    let p_dun = extract_p(tab_dun);
    for ((&pn, &pb), &pd) in p_none.iter().zip(p_bonf.iter()).zip(p_dun.iter()) {
        assert!((pb - (pn * 3.0).min(1.0)).abs() < 1e-10, "Bonferroni p={pb} should equal min(1, 3*raw) for raw={pn}");
        assert!(pd >= pn - 1e-12 && pd <= pb + 1e-12, "Dunnett p={pd} should lie between raw={pn} and Bonferroni={pb}");
    }
    for unsupported in [MultiplicityMethod::NewmanKeuls, MultiplicityMethod::Duncan, MultiplicityMethod::DunnRankSum] {
        let err = run_kind(
            &sh,
            AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                method: OneWayMethod::RepeatedMeasures { geisser_greenhouse: false },
                multiplicity: MultiplicitySpec { method: unsupported, ..MultiplicitySpec::default() },
                ..OneWayAnovaSpec::for_method(OneWayMethod::RepeatedMeasures { geisser_greenhouse: false })
            }),
        )
        .expect_err("all-pairs step-down and rank-sum methods must be rejected on vs-control run-blocked contrasts");
        assert!(matches!(err, StatsError::IncompatibleAnalysisSpec { .. }), "method={unsupported:?} got {err:?}");
    }
}

#[test]
fn singular_reml_checklist_reflects_drop_and_legacy_fallback_policies() {
    use curvebook_doc::RemlZeroVariancePolicy;

    // Singular 2-way RM table (opposite-sign jitter gives zero subject-mean variance).
    let mut g = GroupedTable::new(SubcolumnMode::RawReplicates(3), 2, 2).unwrap();
    for s in 0..3 {
        let jitter = match s {
            0 => -1.0,
            1 => 0.0,
            _ => 1.0,
        };
        g.data_sets[0].cells[0][s] = Cell::number(10.0 + jitter);
        g.data_sets[1].cells[0][s] = Cell::number(15.0 - jitter);
        g.data_sets[0].cells[1][s] = Cell::number(20.0 - jitter);
        g.data_sets[1].cells[1][s] = Cell::number(25.0 + jitter);
    }
    let sh = DataSheet::new("rm2-sing-pol", "Singular RM2 Policy", TableArchetype::Grouped(g)).unwrap();

    for rm_design in [RepeatedMeasuresDesign::ColumnFactorMatched, RepeatedMeasuresDesign::BothFactorsMatched] {
        for (policy, expected_phrase) in
            [(RemlZeroVariancePolicy::DropZeroRandomTerm, "dropped"), (RemlZeroVariancePolicy::LegacyFallback, "fallback")]
        {
            let rs = run_kind(
                &sh,
                AnalysisKind::FactorialAnova(FactorialAnovaSpec {
                    repeated_measures: rm_design,
                    mixed_effects_reml: true,
                    reml_zero_variance_policy: policy,
                    ..FactorialAnovaSpec::default()
                }),
            )
            .unwrap();
            let cl = rs.checklist.iter().find(|c| c.assumption == "REML convergence and variance boundaries").expect("REML boundary checklist item");
            assert!(
                !cl.explanation.contains("retained without automatic simplification"),
                "design={rm_design:?} policy={policy:?} must not claim boundary term was retained: {}",
                cl.explanation
            );
            assert!(
                cl.explanation.to_ascii_lowercase().contains(expected_phrase),
                "design={rm_design:?} policy={policy:?} explanation should describe executed policy ({expected_phrase}): {}",
                cl.explanation
            );
        }
    }
}

#[test]
fn nested_anova_table_exposes_denom_df_column_and_hybrid_footnote() {
    let mut nt = NestedTable::new(3, 4, 3).unwrap();
    for (g, grp) in nt.groups.iter_mut().enumerate() {
        for (r, row) in grp.cells.iter_mut().enumerate() {
            for (b, cell) in row.iter_mut().enumerate() {
                let v = 10.0 + (g as f64) * 3.0 + (b as f64) * 0.9 + (r as f64) * 0.25;
                *cell = Cell::number(v);
            }
        }
    }
    let sh = DataSheet::new("nested-ddf", "Nested Denom df", TableArchetype::Nested(nt)).unwrap();
    let rs = run_kind(&sh, AnalysisKind::NestedComparison(NestedAnalysisSpec::default())).unwrap();
    let tab = tab_by_id(&rs, "nested-anova");
    assert_eq!(tab.column_headers.get(5).map(String::as_str), Some("Denom df"), "headers={:?}", tab.column_headers);
    let ddf = match &tab.rows[0][5] {
        ResultCell::Number { value, .. } => *value,
        other => panic!("expected numeric Denom df in row 0 col 5, got {other:?}"),
    };
    assert!(ddf.is_finite() && ddf > 0.0, "expected finite positive Denom df, got {ddf}");
    assert!(
        tab.footnotes.iter().any(|f| f.contains("denominator df") && f.contains("classical hierarchical decomposition")),
        "expected hybrid SS/df/MS vs REML F/P footnote: {:?}",
        tab.footnotes
    );
}

#[test]
fn run_blocked_rejects_unselected_oob_or_excluded_control_with_named_error() {
    let mut gt = GroupedTable::new(SubcolumnMode::RawReplicates(2), 3, 4).expect("grouped table");
    gt.data_sets[0].title = String::from("Vehicle");
    gt.data_sets[1].title = String::from("LowDose");
    gt.data_sets[2].title = String::from("HighDose");
    for r in 0..4 {
        gt.row_titles[r] = format!("Run {}", r + 1);
        for s in 0..2 {
            let jitter = if s == 0 { -0.2 } else { 0.2 };
            gt.data_sets[0].cells[r][s] = Cell::number(10.0 + (r as f64) + jitter);
            gt.data_sets[1].cells[r][s] = Cell::number(13.0 + (r as f64) + jitter);
            gt.data_sets[2].cells[r][s] = Cell::number(18.0 + (r as f64) + jitter);
        }
    }
    let sheet = DataSheet::new("rb-ctrl-f2", "RunBlocked F2", TableArchetype::Grouped(gt.clone())).expect("sheet");

    // 1. Control column unselected from `selected_data_sets` must NOT silently fall back to column 0.
    let anova_spec = OneWayAnovaSpec {
        method: OneWayMethod::RepeatedMeasures { geisser_greenhouse: false },
        multiplicity: curvebook_doc::MultiplicitySpec {
            method: curvebook_doc::MultiplicityMethod::Dunnett { control_column: 0 },
            control_column: Some(0),
            ..Default::default()
        },
        ..Default::default()
    };
    let mut spec = curvebook_doc::AnalysisSpec::new("rb-unselected-ctrl", "rb-ctrl-f2", AnalysisKind::OneWayAnova(anova_spec.clone())).expect("spec");
    spec.selected_data_sets = vec![1, 2];
    let err = curvebook_stats_anova::run_one_way_anova(&sheet, &spec, &anova_spec).expect_err("unselected control must fail");
    assert!(
        matches!(err, StatsError::ReferenceLevelWithoutData { ref level } if level == "Vehicle"),
        "expected ReferenceLevelWithoutData(\"Vehicle\"), got {err:?}"
    );

    // 2. Out-of-bounds control column fails with InvalidParameter(control_column).
    let err_oob = run_kind(
        &sheet,
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::RepeatedMeasures { geisser_greenhouse: false },
            multiplicity: curvebook_doc::MultiplicitySpec {
                method: curvebook_doc::MultiplicityMethod::HolmBonferroni,
                control_column: Some(9),
                ..Default::default()
            },
            ..Default::default()
        }),
    )
    .expect_err("OOB control must fail");
    assert!(
        matches!(err_oob, StatsError::InvalidParameter { name: "control_column", value } if (value - 9.0).abs() < 1e-12),
        "expected InvalidParameter(control_column = 9), got {err_oob:?}"
    );

    // 3. Control column with every cell excluded names the missing control condition.
    let mut gt_excl = gt;
    assert_eq!(gt_excl.data_sets[1].cells.len(), 4);
    for row in &mut gt_excl.data_sets[1].cells {
        assert_eq!(row.len(), 2);
        for cell in row {
            cell.excluded = true;
        }
    }
    let sheet_excl = DataSheet::new("rb-excl-ctrl", "RunBlocked Excluded", TableArchetype::Grouped(gt_excl)).expect("sheet_excl");
    let err_excl = run_kind(
        &sheet_excl,
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::RepeatedMeasures { geisser_greenhouse: false },
            multiplicity: curvebook_doc::MultiplicitySpec {
                method: curvebook_doc::MultiplicityMethod::Dunnett { control_column: 1 },
                control_column: Some(1),
                ..Default::default()
            },
            ..Default::default()
        }),
    )
    .expect_err("excluded control must fail");
    assert!(
        matches!(err_excl, StatsError::ReferenceLevelWithoutData { ref level } if level == "LowDose"),
        "expected ReferenceLevelWithoutData(\"LowDose\"), got {err_excl:?}"
    );

    // 4. RM one-way REML with an all-excluded column names that condition.
    let mut col = ColumnTable::new(ColumnDesignHint::PairedRepeatedMeasures, 3, 4).expect("col");
    col.data_sets[0].title = String::from("Baseline");
    col.data_sets[1].title = String::from("EmptyArm");
    col.data_sets[2].title = String::from("Final");
    for r in 0..4 {
        col.data_sets[0].cells[r][0] = Cell::number(10.0 + r as f64);
        col.data_sets[1].cells[r][0] = Cell::number(12.0 + r as f64);
        col.data_sets[1].cells[r][0].excluded = true;
        col.data_sets[2].cells[r][0] = Cell::number(15.0 + r as f64);
    }
    let col_sheet = DataSheet::new("rm-reml-empty-arm", "RM REML Empty Arm", TableArchetype::Column(col)).expect("col_sheet");
    let reml_anova =
        OneWayAnovaSpec { mixed_effects_reml: true, ..OneWayAnovaSpec::for_method(OneWayMethod::RepeatedMeasures { geisser_greenhouse: false }) };
    let mut reml_spec =
        curvebook_doc::AnalysisSpec::new("rm-reml-empty-res", "rm-reml-empty-arm", AnalysisKind::OneWayAnova(reml_anova.clone())).expect("reml spec");
    reml_spec.selected_data_sets = vec![0, 1, 2];
    let err_reml = curvebook_stats_anova::run_one_way_anova(&col_sheet, &reml_spec, &reml_anova)
        .expect_err("RM REML with explicitly selected all-excluded arm must fail");
    assert!(
        matches!(err_reml, StatsError::ReferenceLevelWithoutData { ref level } if level == "EmptyArm"),
        "expected ReferenceLevelWithoutData(\"EmptyArm\"), got {err_reml:?}"
    );
}

#[test]
fn f60a_run_blocked_honors_selected_pairs_and_names_missing_conditions() {
    let mut gt = GroupedTable::new(SubcolumnMode::RawReplicates(2), 3, 4).expect("grouped table");
    gt.data_sets[0].title = String::from("Ctrl");
    gt.data_sets[1].title = String::from("Low");
    gt.data_sets[2].title = String::from("High");
    for r in 0..4 {
        gt.row_titles[r] = format!("Run {}", r + 1);
        let run_var = if r % 2 == 0 { -0.1 } else { 0.1 };
        for s in 0..2 {
            let jitter = if s == 0 { -0.2 } else { 0.2 };
            gt.data_sets[0].cells[r][s] = Cell::number(10.0 + (r as f64) + jitter);
            gt.data_sets[1].cells[r][s] = Cell::number(14.0 + (r as f64) + run_var + jitter);
            gt.data_sets[2].cells[r][s] = Cell::number(20.0 + (r as f64) + jitter);
        }
    }
    let sheet = DataSheet::new("rb-f60a", "RunBlocked F60a", TableArchetype::Grouped(gt.clone())).expect("sheet");

    // 1. Selected pair [[1, 2]] compares `Low` vs `High` (diff = -6.0), NOT vs `Ctrl`.
    let rs = run_kind(
        &sheet,
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::RepeatedMeasures { geisser_greenhouse: false },
            multiplicity: curvebook_doc::MultiplicitySpec {
                method: curvebook_doc::MultiplicityMethod::Bonferroni,
                selected_pairs: Some(vec![(1, 2)]),
                ..Default::default()
            },
            ..Default::default()
        }),
    )
    .expect("selected_pairs run-blocked result");
    assert_eq!(rs.pairwise_comparisons.len(), 1);
    let pw = &rs.pairwise_comparisons[0];
    assert_eq!((pw.group_a, pw.group_b), (1, 2));
    assert_eq!((pw.label_a.as_str(), pw.label_b.as_str()), ("Low", "High"));
    assert!((pw.estimate_diff.expect("diff") - (-6.0)).abs() < 1e-10, "expected Low - High = -6.0, got {:?}", pw.estimate_diff);
    let tab = tab_by_id(&rs, "run-blocked-contrasts");
    assert_eq!(tab.row_labels, vec!["Low - High"]);
    assert!(tab.footnotes.iter().any(|f| f.contains("selected within-run contrast")), "footnotes={:?}", tab.footnotes);

    // 2. Unselected column in `selected_pairs` fails naming the missing condition (`High`).
    let anova_unsel = OneWayAnovaSpec {
        method: OneWayMethod::RepeatedMeasures { geisser_greenhouse: false },
        multiplicity: curvebook_doc::MultiplicitySpec {
            method: curvebook_doc::MultiplicityMethod::Bonferroni,
            selected_pairs: Some(vec![(0, 2)]),
            ..Default::default()
        },
        ..Default::default()
    };
    let mut spec_unsel = curvebook_doc::AnalysisSpec::new("rb-f60a-unsel", "rb-f60a", AnalysisKind::OneWayAnova(anova_unsel.clone())).expect("spec");
    spec_unsel.selected_data_sets = vec![0, 1];
    let err_unsel = curvebook_stats_anova::run_one_way_anova(&sheet, &spec_unsel, &anova_unsel).expect_err("unselected pair member must fail");
    assert!(matches!(err_unsel, StatsError::ReferenceLevelWithoutData { ref level } if level == "High"), "{err_unsel:?}");

    // 3. Excluded column in `selected_pairs` fails naming the excluded condition (`High`).
    let mut gt_excl = gt;
    assert_eq!(gt_excl.data_sets[2].cells.len(), 4);
    for row in &mut gt_excl.data_sets[2].cells {
        assert_eq!(row.len(), 2);
        for cell in row {
            cell.excluded = true;
        }
    }
    let sheet_excl = DataSheet::new("rb-f60a-excl", "RunBlocked F60a Excl", TableArchetype::Grouped(gt_excl)).expect("sheet_excl");
    let err_excl = run_kind(&sheet_excl, AnalysisKind::OneWayAnova(anova_unsel)).expect_err("excluded pair member must fail");
    assert!(matches!(err_excl, StatsError::ReferenceLevelWithoutData { ref level } if level == "High"), "{err_excl:?}");

    // 4. Poisoned/OOB column in `selected_pairs` fails with InvalidParameter(selected_pairs).
    let poison = curvebook_doc::MAX_DATA_SETS + 1;
    let err_poison = run_kind(
        &sheet,
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::RepeatedMeasures { geisser_greenhouse: false },
            multiplicity: curvebook_doc::MultiplicitySpec {
                method: curvebook_doc::MultiplicityMethod::Bonferroni,
                selected_pairs: Some(vec![(0, poison)]),
                ..Default::default()
            },
            ..Default::default()
        }),
    )
    .expect_err("poisoned pair member must fail");
    assert!(
        matches!(err_poison, StatsError::InvalidParameter { name: "selected_pairs", value } if (value - poison as f64).abs() < 1e-12),
        "{err_poison:?}"
    );
}
