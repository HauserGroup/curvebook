use super::*;
use curvebook_doc::Cell;
use curvebook_doc::{ColumnDesignHint, ColumnTable, DescriptiveSpec, MonteCarloTrackedScalar, ResultScalarEntry};

fn fixture_with_downstream() -> (ProjectDocument, DataSheet, SheetId) {
    let mut doc = ProjectDocument::new("mc-budget-test").unwrap();
    let mut col = ColumnTable::new(ColumnDesignHint::default(), 1, 8).unwrap();
    if let Some(ds_col) = col.data_sets.first_mut() {
        for (r, row) in ds_col.cells.iter_mut().enumerate() {
            if let Some(cell) = row.first_mut() {
                #[allow(clippy::cast_precision_loss)]
                {
                    *cell = Cell::number((r + 1) as f64);
                }
            }
        }
    }
    let src_id = SheetId::new("ds-src");
    let source_ds = DataSheet::new(src_id.clone(), "Source", TableArchetype::Column(col)).unwrap();
    doc.data_sheets.push(source_ds.clone());

    let down_id = SheetId::new("res-desc");
    let down_spec = AnalysisSpec::new(down_id.clone(), src_id, AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap();
    let down_rs = ResultSheet::new(down_spec).unwrap();
    doc.result_sheets.push(down_rs);

    (doc, source_ds, down_id)
}

fn tracked_mean(count: usize, down_id: &SheetId) -> Vec<MonteCarloTrackedScalar> {
    (0..count)
        .map(|idx| MonteCarloTrackedScalar {
            label: format!("Mean_{idx}"),
            result_sheet_id: Some(down_id.clone()),
            parameter_key: String::from("Mean"),
            data_set_index: Some(0),
        })
        .collect()
}

fn mc_result_sheet(source_id: &SheetId, mc: MonteCarloSpec) -> ResultSheet {
    let spec = AnalysisSpec::new(SheetId::new("res-mc"), source_id.clone(), AnalysisKind::MonteCarloSimulation(mc)).unwrap();
    ResultSheet::new(spec).unwrap()
}

fn stub_descriptive_executor(scratch: &mut ProjectDocument, cid: &SheetId, _cancelled: Option<&AtomicBool>) -> Result<bool, MonteCarloSheetError> {
    if let Some(rs) = scratch.result_sheet_mut(cid) {
        rs.scalars = vec![ResultScalarEntry { key: String::from("Mean"), data_set_index: Some(0), value: 4.5, units: None }];
        rs.status = ResultStatus::UpToDate;
        Ok(true)
    } else {
        Ok(false)
    }
}

#[test]
fn sample_budget_constants_match_doc_limits() {
    assert_eq!(MAX_MC_TRACKED_SCALARS, 64);
    assert_eq!(MAX_MC_HIT_RULES, 64);
    assert_eq!(MAX_MC_TOTAL_SAMPLES, 2_000_000);
    assert_eq!(MAX_MC_SAMPLE_BYTES, 32_000_000);
    assert!(matches!(validate_sample_budget(usize::MAX, 2), Err(MonteCarloExecError::Domain(_))));
}

fn mc_result_sheet_unchecked(source_id: &SheetId, mc: MonteCarloSpec) -> ResultSheet {
    let valid = AnalysisSpec::new(SheetId::new("res-mc"), source_id.clone(), AnalysisKind::MonteCarloSimulation(MonteCarloSpec::default())).unwrap();
    let mut rs = ResultSheet::new(valid).unwrap();
    rs.analysis.kind = AnalysisKind::MonteCarloSimulation(mc);
    rs
}

#[test]
fn hostile_tracked_scalars_exceeding_count_limit_rejected_before_iterations() {
    let (doc, source_ds, down_id) = fixture_with_downstream();
    for scalar_count in [5_000_usize, 65_usize] {
        let mc = MonteCarloSpec {
            seed: 7,
            iterations: MonteCarloSpec::MAX_ITERATIONS,
            downstream_result_sheet_id: Some(down_id.clone()),
            tracked_scalars: tracked_mean(scalar_count, &down_id),
            hit_rules: Vec::new(),
            exclude_flagged_fits: false,
        };
        assert!(
            matches!(
                AnalysisSpec::new(SheetId::new("res-mc"), source_ds.id.clone(), AnalysisKind::MonteCarloSimulation(mc.clone())),
                Err(curvebook_doc::DocError::TooManyDataSets { count, max }) if count == scalar_count && max == MAX_MC_TRACKED_SCALARS
            ),
            "AnalysisSpec::new must reject {scalar_count} tracked_scalars at construction"
        );
        let existing = mc_result_sheet_unchecked(&source_ds.id, mc);
        // Passing a pre-set cancellation flag proves validation fails before entering the iteration loop.
        let cancelled = AtomicBool::new(true);
        let res = run_monte_carlo_with_executor(&doc, &existing, &source_ds, Some(&cancelled), stub_descriptive_executor);
        assert!(
            matches!(res, Err(MonteCarloExecError::Domain(ref msg)) if msg.contains("tracked_scalars")),
            "expected Domain rejection for {scalar_count} tracked_scalars, got {res:?}"
        );
    }
}

#[test]
fn hostile_total_samples_exceeding_budget_rejected_before_iterations() {
    let (doc, source_ds, down_id) = fixture_with_downstream();
    let mc = MonteCarloSpec {
        seed: 7,
        iterations: MonteCarloSpec::MAX_ITERATIONS,
        downstream_result_sheet_id: Some(down_id.clone()),
        tracked_scalars: tracked_mean(21, &down_id),
        hit_rules: Vec::new(),
        exclude_flagged_fits: false,
    };
    let existing = mc_result_sheet(&source_ds.id, mc);
    let cancelled = AtomicBool::new(true);
    let res = run_monte_carlo_with_executor(&doc, &existing, &source_ds, Some(&cancelled), stub_descriptive_executor);
    assert!(
        matches!(res, Err(MonteCarloExecError::Domain(ref msg)) if msg.contains("safety budget")),
        "expected Domain budget rejection for 100_000 x 21 samples, got {res:?}"
    );
}

#[test]
fn hit_rules_exceeding_limit_rejected_cleanly() {
    let (doc, source_ds, down_id) = fixture_with_downstream();
    let hit_rules =
        (0..65).map(|_| MonteCarloHitRule { scalar_index: 0, op: MonteCarloHitOp::GreaterOrEqual, threshold: 0.0, upper_threshold: None }).collect();
    let mc = MonteCarloSpec {
        seed: 7,
        iterations: 10,
        downstream_result_sheet_id: Some(down_id.clone()),
        tracked_scalars: tracked_mean(1, &down_id),
        hit_rules,
        exclude_flagged_fits: false,
    };
    assert!(
        matches!(
            AnalysisSpec::new(SheetId::new("res-mc"), source_ds.id.clone(), AnalysisKind::MonteCarloSimulation(mc.clone())),
            Err(curvebook_doc::DocError::TooManyDataSets { count: 65, max }) if max == MAX_MC_HIT_RULES
        ),
        "AnalysisSpec::new must reject 65 hit_rules at construction"
    );
    let existing = mc_result_sheet_unchecked(&source_ds.id, mc);
    let res = run_monte_carlo_with_executor(&doc, &existing, &source_ds, None, stub_descriptive_executor);
    assert!(
        matches!(res, Err(MonteCarloExecError::Domain(ref msg)) if msg.contains("hit_rules")),
        "expected Domain rejection for 65 hit_rules, got {res:?}"
    );
}

#[test]
fn boundary_validate_spec_exact_budget_passes_and_plus_one_fails() {
    let (doc, source_ds, down_id) = fixture_with_downstream();
    let hit_rules = (0..MAX_MC_HIT_RULES)
        .map(|_| MonteCarloHitRule { scalar_index: 0, op: MonteCarloHitOp::GreaterOrEqual, threshold: 0.0, upper_threshold: None })
        .collect();

    let mc_exact = MonteCarloSpec {
        seed: 42,
        iterations: MonteCarloSpec::MAX_ITERATIONS,
        downstream_result_sheet_id: Some(down_id.clone()),
        tracked_scalars: tracked_mean(20, &down_id),
        hit_rules,
        exclude_flagged_fits: false,
    };
    let existing_exact = mc_result_sheet(&source_ds.id, mc_exact.clone());
    assert!(validate_monte_carlo_spec(&doc, &existing_exact, &mc_exact).is_ok());

    let mc_over = MonteCarloSpec {
        seed: 42,
        iterations: MonteCarloSpec::MAX_ITERATIONS,
        downstream_result_sheet_id: Some(down_id.clone()),
        tracked_scalars: tracked_mean(21, &down_id),
        hit_rules: Vec::new(),
        exclude_flagged_fits: false,
    };
    let existing_over = mc_result_sheet(&source_ds.id, mc_over.clone());
    assert!(matches!(validate_monte_carlo_spec(&doc, &existing_over, &mc_over), Err(MonteCarloExecError::Domain(_))));
}

#[test]
fn boundary_64_tracked_scalars_with_compact_iterations_succeeds() {
    let (doc, source_ds, down_id) = fixture_with_downstream();
    let mc = MonteCarloSpec {
        seed: 42,
        iterations: 10,
        downstream_result_sheet_id: Some(down_id.clone()),
        tracked_scalars: tracked_mean(MAX_MC_TRACKED_SCALARS, &down_id),
        hit_rules: vec![MonteCarloHitRule { scalar_index: 0, op: MonteCarloHitOp::GreaterOrEqual, threshold: 0.0, upper_threshold: None }],
        exclude_flagged_fits: false,
    };
    let existing = mc_result_sheet(&source_ds.id, mc);
    let result = run_monte_carlo_with_executor(&doc, &existing, &source_ds, None, stub_descriptive_executor)
        .expect("64 tracked scalars x 10 iterations should succeed");
    assert_eq!(result.status, ResultStatus::UpToDate);
    assert_eq!(result.lookup_scalar("RetainedIterations", None), Some(10.0));
    let summary_all = result.tabs.iter().find(|t| t.id == "mc-summary-all").expect("mc-summary-all tab");
    assert_eq!(summary_all.rows.len(), MAX_MC_TRACKED_SCALARS);
}

#[test]
fn cooperative_cancellation_returns_cancelled_error() {
    let (doc, source_ds, down_id) = fixture_with_downstream();
    let mc = MonteCarloSpec {
        seed: 42,
        iterations: 10,
        downstream_result_sheet_id: Some(down_id.clone()),
        tracked_scalars: tracked_mean(1, &down_id),
        hit_rules: Vec::new(),
        exclude_flagged_fits: false,
    };
    let existing = mc_result_sheet(&source_ds.id, mc);
    let cancelled = AtomicBool::new(true);
    let res = run_monte_carlo_with_executor(&doc, &existing, &source_ds, Some(&cancelled), stub_descriptive_executor);
    assert!(matches!(res, Err(MonteCarloExecError::Cancelled(_))), "expected Cancelled error, got {res:?}");
}

#[test]
fn infer_bootstrap_design_context_marks_paired_yuen_t_as_column_paired() {
    let mut doc = ProjectDocument::new("PairedYuenBoot").expect("doc");
    let spec = AnalysisSpec::new(
        "res-pyuen",
        "d1",
        AnalysisKind::TwoGroupComparison(curvebook_doc::TwoGroupSpec { method: curvebook_doc::TwoGroupMethod::PairedYuenT, ..Default::default() }),
    )
    .expect("spec");
    doc.add_result_sheet(ResultSheet::new(spec).expect("rs")).expect("add");
    let ctx = infer_bootstrap_design_context(&doc, &[SheetId::new("res-pyuen")]);
    assert!(ctx.column_paired, "CB-811: PairedYuenT must enable paired column resampling");
}

#[test]
fn summarize_distribution_and_result_sheet_handle_extreme_scales_without_underflow_or_non_finite_scalars() {
    // 1e-200 must not underflow SD/SEM to 0; 1e200 and +-1e308 must not leak +Inf/NaN into scalars/tabs.
    let lo = crate::report::summarize_distribution(&[1e-200, 2e-200, 3e-200]).expect("lo summary");
    assert!((lo.mean - 2e-200).abs() <= 1e-212);
    let lo_sd = lo.sd.expect("lo sd");
    assert!(lo_sd > 0.0 && (lo_sd - 1e-200).abs() <= 1e-212, "lo_sd={lo_sd:e}");
    let lo_sem = lo.sem.expect("lo sem");
    let exp_lo_sem = 1e-200 / 3.0_f64.sqrt();
    assert!((lo_sem - exp_lo_sem).abs() <= 1e-12 * exp_lo_sem, "lo_sem={lo_sem:e}");

    let hi = crate::report::summarize_distribution(&[1e200, 2e200, 3e200]).expect("hi summary");
    assert!((hi.mean - 2e200).abs() <= 1e188);
    let hi_sd = hi.sd.expect("hi sd");
    assert!(hi_sd.is_finite() && (hi_sd - 1e200).abs() <= 1e188, "hi_sd={hi_sd:e}");

    let ext = crate::report::summarize_distribution(&[-1e308, 1e308]).expect("ext summary");
    assert_eq!(ext.mean, 0.0);
    let exp_ext_sd = 2.0_f64.sqrt() * 1e308;
    assert!((ext.sd.expect("ext sd") - exp_ext_sd).abs() <= 1e-12 * exp_ext_sd);
    assert!(ext.iqr.is_none(), "overflowing q3 - q1 must yield None IQR, got {:?}", ext.iqr);

    let ovf_sd = crate::report::summarize_distribution(&[-1.5e308, 1.5e308]).expect("ovf sd summary");
    assert!(ovf_sd.sd.is_none(), "overflowing SD must be filtered to None");
    assert!((ovf_sd.sem.expect("finite sem") - 1.5e308).abs() <= 1e-12 * 1.5e308);

    // End-to-end result sheet with extreme samples emits zero non-finite scalars or ResultCell::Number values.
    let (_doc, source_ds, down_id) = fixture_with_downstream();
    let mc = MonteCarloSpec {
        seed: 7,
        iterations: 2,
        downstream_result_sheet_id: Some(down_id.clone()),
        tracked_scalars: tracked_mean(1, &down_id),
        hit_rules: Vec::new(),
        exclude_flagged_fits: false,
    };
    let existing = mc_result_sheet(&source_ds.id, mc.clone());
    let tracked = vec![crate::ResolvedTrackedScalar {
        target_sheet_id: Some(down_id),
        parameter_key: String::from("Mean"),
        data_set_index: Some(0),
        tracked_group_key: None,
        label: String::from("ExtremeMean"),
        builtin_fallback: None,
    }];
    let samples = vec![vec![-1.5e308, 1.5e308]];
    let counts = crate::MonteCarloCounts {
        requested: 2,
        completed: 2,
        retained: 2,
        retained_flagged: 0,
        excluded_flagged: 0,
        failed: 0,
        missing_scalar: 0,
        hits: 2,
        not_hits: 0,
    };
    let sheet = crate::report::build_monte_carlo_result_sheet(crate::report::MonteCarloSummaryInput {
        existing: &existing,
        mc: &mc,
        bootstrap_unit: None,
        tracked: &tracked,
        exclude_flagged: false,
        counts: &counts,
        first_failure_message: None,
        all_samples: &samples,
        hit_samples: &samples,
        not_hit_samples: &[Vec::new()],
        preview_all: &[],
        preview_hits: &[],
        preview_not_hits: &[],
        analyzable_rows: &[(1, true, vec![-1.5e308]), (2, true, vec![1.5e308])],
    })
    .expect("build result sheet");
    assert!(sheet.scalars.iter().all(|s| s.value.is_finite()), "non-finite scalar leaked into Monte Carlo result");
    for tab in &sheet.tabs {
        for row in &tab.rows {
            for cell in row {
                if let curvebook_doc::ResultCell::Number { value, .. } = cell {
                    assert!(value.is_finite(), "non-finite ResultCell::Number in tab {}: {value}", tab.id);
                }
            }
        }
    }
}

#[test]
fn sample_binomial_rare_events_and_multinomial_extreme_weights_and_dynamic_range() {
    // rare event p = 1e-17, n = 1e18 (np = 10) must not collapse to 0 due to (1.0 - p) rounding to 1.0.
    let mut rng = curvebook_math::DeterministicRng::from_seed(12_345);
    let n_trials = 1_000_000_000_000_000_000_u64;
    let p_rare = 1e-17_f64;
    let draws = 1_000_usize;
    let mut total = 0_u64;
    let mut nonzero = 0_usize;
    for _ in 0..draws {
        let x = crate::resample::sample_binomial(&mut rng, n_trials, p_rare);
        total = total.saturating_add(x);
        if x > 0 {
            nonzero += 1;
        }
    }
    let emp_mean = (total as f64) / (draws as f64);
    assert!(nonzero > 990, "expected >99% nonzero draws for Binomial(1e18, 1e-17) ~ Poisson(10), got {nonzero}/{draws}");
    assert!((emp_mean - 10.0).abs() < 0.6, "expected empirical mean ~10.0, got {emp_mean}");

    // (a): weights summing past f64::MAX ([1e308, 1e308]) must split ~50/50 instead of dumping 100% into last cell.
    let mut ct_huge = curvebook_doc::ContingencyTable::new(2, 1).unwrap();
    ct_huge.data_sets[0].cells[0][0] = Cell::number(1e308);
    ct_huge.data_sets[1].cells[0][0] = Cell::number(1e308);
    let huge_sheet = DataSheet::new("ct-huge", "Huge", TableArchetype::Contingency(ct_huge)).unwrap();
    let design = crate::BootstrapDesignContext { column_paired: false, grouped_rm: curvebook_doc::RepeatedMeasuresDesign::None };
    let boot_huge = crate::resample::bootstrap_resample_datasheet(&huge_sheet, design, 99, None).unwrap();
    let TableArchetype::Contingency(res_huge) = &boot_huge.archetype else { panic!("expected Contingency") };
    let c0 = res_huge.data_sets[0].cells[0][0].active_number().unwrap();
    let c1 = res_huge.data_sets[1].cells[0][0].active_number().unwrap();
    let frac0 = c0 / (c0 + c1);
    assert!((frac0 - 0.5).abs() < 1e-4, "expected ~50/50 split on [1e308, 1e308], got frac0={frac0}");

    // (b): wide dynamic range [1e16, 1e4, 1e4] must preserve balanced 50/50 conditional split across trailing categories.
    let mut ct_wide = curvebook_doc::ContingencyTable::new(3, 1).unwrap();
    ct_wide.data_sets[0].cells[0][0] = Cell::number(1e16);
    ct_wide.data_sets[1].cells[0][0] = Cell::number(1e4);
    ct_wide.data_sets[2].cells[0][0] = Cell::number(1e4);
    let wide_sheet = DataSheet::new("ct-wide", "Wide", TableArchetype::Contingency(ct_wide)).unwrap();
    let mut sum1 = 0.0_f64;
    let mut sum2 = 0.0_f64;
    for seed in 1..=200_u64 {
        let boot = crate::resample::bootstrap_resample_datasheet(&wide_sheet, design, seed, None).unwrap();
        let TableArchetype::Contingency(res) = &boot.archetype else { panic!("expected Contingency") };
        sum1 += res.data_sets[1].cells[0][0].active_number().unwrap();
        sum2 += res.data_sets[2].cells[0][0].active_number().unwrap();
    }
    let tail_ratio = sum1 / (sum1 + sum2);
    assert!(sum1 > 0.0 && sum2 > 0.0 && (tail_ratio - 0.5).abs() < 0.05, "expected balanced trailing split, got sum1={sum1}, sum2={sum2}");
}

#[test]
fn sample_binomial_handles_u64_max_without_i64_wrap_and_btpe_moments() {
    // n > i64::MAX must never overflow/wrap signed arithmetic in BTPE, and draws must
    // remain in [0, n] with empirical mean matching n * p.
    let mut rng = curvebook_math::DeterministicRng::from_seed(2026);
    for (n, p) in [(u64::MAX, 0.25_f64), (u64::MAX, 0.5_f64), ((i64::MAX as u64) + 10_000, 0.3_f64)] {
        let mut sum_ratio = 0.0_f64;
        let reps = 200_usize;
        for _ in 0..reps {
            let y = crate::resample::sample_binomial(&mut rng, n, p);
            assert!(y <= n);
            sum_ratio += (y as f64) / (n as f64);
        }
        let mean_ratio = sum_ratio / (reps as f64);
        assert!((mean_ratio - p).abs() < 1e-4, "Binomial({n}, {p}) mean ratio drifted: {mean_ratio}");
    }

    // BTPE regime (n = 64, p = 0.5 => np = 32 >= 30): check unbiased mean and variance.
    let n_btpe = 64_u64;
    let p_btpe = 0.5_f64;
    let reps = 20_000_usize;
    let mut s1 = 0.0_f64;
    let mut s2 = 0.0_f64;
    for _ in 0..reps {
        let y = crate::resample::sample_binomial(&mut rng, n_btpe, p_btpe);
        assert!(y <= n_btpe);
        let yf = y as f64;
        s1 += yf;
        s2 += yf * yf;
    }
    let emp_mean = s1 / (reps as f64);
    let emp_var = s2 / (reps as f64) - emp_mean * emp_mean;
    assert!((emp_mean - 32.0).abs() < 0.15, "BTPE empirical mean={emp_mean}, expected ~32.0");
    assert!((emp_var - 16.0).abs() < 0.6, "BTPE empirical var={emp_var}, expected ~16.0");
}

#[test]
fn builtin_fallback_extraction_and_partition_summary_scalars_match_tabs() {
    // Single-pass cached DistSummary extraction for builtin Mean/SD/Median and precomputed
    // partition summaries in build_monte_carlo_result_sheet stay consistent with tabs.
    let mut col = curvebook_doc::ColumnTable::new(curvebook_doc::ColumnDesignHint::UnpairedReplicates, 1, 5).unwrap();
    for (r, v) in [2.0, 4.0, 6.0, 8.0, 20.0].into_iter().enumerate() {
        col.data_sets[0].cells[r][0] = Cell::number(v);
    }
    let sim_ds = DataSheet::new("sim-cache", "Sim", TableArchetype::Column(col)).unwrap();
    let scratch = ProjectDocument::new("scratch").unwrap();
    let tracked = vec![
        crate::ResolvedTrackedScalar {
            label: String::from("Mean"),
            target_sheet_id: None,
            parameter_key: String::from("Mean"),
            data_set_index: None,
            tracked_group_key: None,
            builtin_fallback: Some(crate::BuiltinSimSummary::Mean),
        },
        crate::ResolvedTrackedScalar {
            label: String::from("SD"),
            target_sheet_id: None,
            parameter_key: String::from("SD"),
            data_set_index: None,
            tracked_group_key: None,
            builtin_fallback: Some(crate::BuiltinSimSummary::Sd),
        },
        crate::ResolvedTrackedScalar {
            label: String::from("Median"),
            target_sheet_id: None,
            parameter_key: String::from("Median"),
            data_set_index: None,
            tracked_group_key: None,
            builtin_fallback: Some(crate::BuiltinSimSummary::Median),
        },
    ];
    let vals = crate::chain::extract_tracked_values(&scratch, Some(&sim_ds), &tracked);
    // oracle: exact closed-form moments for [2, 4, 6, 8, 20]: mean = 8, s = sqrt(200 / 4) = sqrt(50) = 7.0710678118654755, median = 6
    assert!((vals[0].unwrap() - 8.0).abs() < 1e-12);
    assert!((vals[1].unwrap() - 7.071_067_811_865_475_5).abs() < 1e-10);
    assert!((vals[2].unwrap() - 6.0).abs() < 1e-12);

    // Build report with Hits and Not Hits partitions and verify tab/scalar parity.
    let mc = MonteCarloSpec::default();
    let spec = AnalysisSpec::new("mc-par", "sim-cache", AnalysisKind::MonteCarloSimulation(mc.clone())).unwrap();
    let existing = ResultSheet::new(spec).unwrap();
    let counts = crate::MonteCarloCounts {
        requested: 4,
        completed: 4,
        retained: 4,
        retained_flagged: 0,
        excluded_flagged: 0,
        failed: 0,
        missing_scalar: 0,
        hits: 2,
        not_hits: 2,
    };
    let single_tracked = vec![tracked[0].clone()];
    let sheet = crate::report::build_monte_carlo_result_sheet(crate::report::MonteCarloSummaryInput {
        existing: &existing,
        mc: &mc,
        bootstrap_unit: None,
        tracked: &single_tracked,
        exclude_flagged: false,
        counts: &counts,
        first_failure_message: None,
        all_samples: &[vec![1.0, 2.0, 5.0, 6.0]],
        hit_samples: &[vec![5.0, 6.0]],
        not_hit_samples: &[vec![1.0, 2.0]],
        preview_all: &[],
        preview_hits: &[],
        preview_not_hits: &[],
        analyzable_rows: &[],
    })
    .unwrap();
    assert!((sheet.lookup_scalar("Mean (All Mean)", None).unwrap() - 3.5).abs() < 1e-12);
    assert!((sheet.lookup_scalar("Mean (Hits Mean)", None).unwrap() - 5.5).abs() < 1e-12);
    assert!((sheet.lookup_scalar("Mean (Not Hits Mean)", None).unwrap() - 1.5).abs() < 1e-12);
    let all_tab = sheet.tabs.iter().find(|t| t.id == "mc-summary-all").unwrap();
    assert_eq!(all_tab.rows[0][1].as_f64().unwrap(), 3.5);
}

#[test]
fn column_table_multivariate_pca_preserves_row_pairing_in_bootstrap() {
    let mut doc = ProjectDocument::new("mc-pca-col").unwrap();
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 10).unwrap();
    for r in 0..10 {
        let x = (r + 1) as f64;
        col.data_sets[0].cells[r][0] = Cell::number(x);
        col.data_sets[1].cells[r][0] = Cell::number(2.0 * x);
    }
    let ds = DataSheet::new("ds-pca", "PCA Col", TableArchetype::Column(col)).unwrap();
    doc.add_data_sheet(ds.clone()).unwrap();

    let pca_spec = AnalysisSpec::new(
        "res-pca",
        "ds-pca",
        AnalysisKind::Multivariate(curvebook_doc::MultivariateSpec::Pca {
            standardize: true,
            parallel_analysis_seed: None,
            pcr_outcome_column: None,
            retention_rule: curvebook_doc::PcaRetentionRule::default(),
            emit_extra_matrices: false,
        }),
    )
    .unwrap();
    doc.add_result_sheet(ResultSheet::new(pca_spec).unwrap()).unwrap();

    let ctx = infer_bootstrap_design_context(&doc, &[SheetId::new("res-pca")]);
    assert!(ctx.column_paired, "Multivariate PCA on Column table must preserve row pairing");

    for seed in 1..=50_u64 {
        let resampled = crate::resample::bootstrap_resample_datasheet(&ds, ctx, seed, None).unwrap();
        let TableArchetype::Column(rc) = &resampled.archetype else { panic!("expected Column") };
        for r in 0..10 {
            let x = rc.data_sets[0].cells[r][0].active_number().unwrap();
            let y = rc.data_sets[1].cells[r][0].active_number().unwrap();
            assert!((y - 2.0 * x).abs() < 1e-12, "row {r} pairing broken for seed {seed}: x={x}, y={y}");
        }
    }

    // RowStatistics, MultipleRowTTests, and RowTotal FractionOfTotal also require row pairing;
    // DescriptiveStats stays column-independent.
    let rs_spec = AnalysisSpec::new("res-rowstats", "ds-pca", AnalysisKind::RowStatistics(curvebook_doc::RowStatisticsSpec::default())).unwrap();
    let fot_spec = AnalysisSpec::new(
        "res-fot-row",
        "ds-pca",
        AnalysisKind::FractionOfTotal(curvebook_doc::FractionOfTotalSpec { denominator: FractionDenominator::RowTotal, ..Default::default() }),
    )
    .unwrap();
    let desc_spec = AnalysisSpec::new("res-desc", "ds-pca", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap();
    doc.add_result_sheet(ResultSheet::new(rs_spec).unwrap()).unwrap();
    doc.add_result_sheet(ResultSheet::new(fot_spec).unwrap()).unwrap();
    doc.add_result_sheet(ResultSheet::new(desc_spec).unwrap()).unwrap();

    assert!(infer_bootstrap_design_context(&doc, &[SheetId::new("res-rowstats")]).column_paired);
    assert!(infer_bootstrap_design_context(&doc, &[SheetId::new("res-fot-row")]).column_paired);
    assert!(!infer_bootstrap_design_context(&doc, &[SheetId::new("res-desc")]).column_paired);
}

#[test]
fn bootstrap_xy_mv_and_survival_skip_trailing_blank_rows() {
    let design = BootstrapDesignContext { column_paired: false, grouped_rm: RepeatedMeasuresDesign::None };

    // XY table with 5 filled rows + 7 trailing blank rows.
    let mut xy = curvebook_doc::XyTable::new(curvebook_doc::SubcolumnMode::Single, 1, 12).unwrap();
    for r in 0..5 {
        xy.x_cells[r][0] = Cell::number((r + 1) as f64);
        xy.data_sets[0].cells[r][0] = Cell::number(((r + 1) * 10) as f64);
    }
    let xy_ds = DataSheet::new("xy-blank", "XY Blank", TableArchetype::Xy(xy)).unwrap();
    for seed in 1..=100_u64 {
        let boot = crate::resample::bootstrap_resample_datasheet(&xy_ds, design, seed, None).unwrap();
        let TableArchetype::Xy(bxy) = &boot.archetype else { panic!("expected XY") };
        for r in 0..5 {
            let xv = bxy.x_cells[r][0].active_number().expect("active X in row 0..5");
            let yv = bxy.data_sets[0].cells[r][0].active_number().expect("active Y in row 0..5");
            assert!((yv - 10.0 * xv).abs() < 1e-12);
        }
        for r in 5..12 {
            assert!(bxy.x_cells[r][0].is_empty(), "trailing XY blank row {r} must stay blank");
            assert!(bxy.data_sets[0].cells[r][0].is_empty(), "trailing XY blank Y row {r} must stay blank");
        }
    }

    // MultipleVariables table with 5 filled rows + 7 trailing blank rows.
    let mut mv = curvebook_doc::MultipleVariablesTable::new(2, 12).unwrap();
    for r in 0..5 {
        mv.variables[0].cells[r] = Cell::number((r + 1) as f64);
        mv.variables[1].cells[r] = Cell::number(((r + 1) * 3) as f64);
    }
    let mv_ds = DataSheet::new("mv-blank", "MV Blank", TableArchetype::MultipleVariables(mv)).unwrap();
    for seed in 1..=100_u64 {
        let boot = crate::resample::bootstrap_resample_datasheet(&mv_ds, design, seed, None).unwrap();
        let TableArchetype::MultipleVariables(bmv) = &boot.archetype else { panic!("expected MV") };
        for r in 0..5 {
            let a = bmv.variables[0].cells[r].active_number().expect("active MV col0");
            let b = bmv.variables[1].cells[r].active_number().expect("active MV col1");
            assert!((b - 3.0 * a).abs() < 1e-12);
        }
        for r in 5..12 {
            assert!(bmv.variables[0].cells[r].is_empty(), "trailing MV blank row {r} must stay blank");
            assert!(bmv.variables[1].cells[r].is_empty(), "trailing MV blank row {r} must stay blank");
        }
    }

    // Survival table with 5 filled rows + 7 trailing blank rows.
    let mut surv = curvebook_doc::SurvivalTable::new(1, 12).unwrap();
    for r in 0..5 {
        surv.times[r] = Cell::number(((r + 1) * 5) as f64);
        surv.cohorts[0].cells[r][0] = Cell::number(1.0);
    }
    let surv_ds = DataSheet::new("surv-blank", "Surv Blank", TableArchetype::Survival(surv)).unwrap();
    for seed in 1..=100_u64 {
        let boot = crate::resample::bootstrap_resample_datasheet(&surv_ds, design, seed, None).unwrap();
        let TableArchetype::Survival(bs) = &boot.archetype else { panic!("expected Survival") };
        for r in 0..5 {
            assert!(bs.times[r].active_number().is_some(), "active Survival row {r} must stay filled");
            assert_eq!(bs.cohorts[0].cells[r][0].active_number(), Some(1.0));
        }
        for r in 5..12 {
            assert!(bs.times[r].is_empty(), "trailing Survival blank row {r} must stay blank");
            assert!(bs.cohorts[0].cells[r][0].is_empty(), "trailing Survival blank cohort row {r} must stay blank");
        }
    }
}

#[test]
fn parts_of_whole_bootstrap_rejects_fractions_and_percentages_before_first_iteration() {
    for bad_slices in [[0.4, 0.3, 0.2, 0.1], [12.5, 37.5, 25.0, 25.0]] {
        let mut pow = curvebook_doc::PartsOfWholeTable::new(1, 4).unwrap();
        for (r, v) in bad_slices.into_iter().enumerate() {
            pow.data_sets[0].cells[r][0] = Cell::number(v);
        }
        let ds = DataSheet::new("pow-frac", "Fractions", TableArchetype::PartsOfWhole(pow)).unwrap();
        let mut doc = ProjectDocument::new("pow-test").unwrap();
        doc.add_data_sheet(ds.clone()).unwrap();
        let mc = MonteCarloSpec {
            seed: 1,
            iterations: 50,
            downstream_result_sheet_id: None,
            tracked_scalars: Vec::new(),
            hit_rules: Vec::new(),
            exclude_flagged_fits: false,
        };
        let existing = mc_result_sheet(&ds.id, mc);
        let cancelled = AtomicBool::new(true);
        let res = run_monte_carlo_with_executor(&doc, &existing, &ds, Some(&cancelled), stub_descriptive_executor);
        assert!(
            matches!(res, Err(MonteCarloExecError::Domain(ref msg)) if msg.contains("non-integer")),
            "expected upfront non-integer rejection for {bad_slices:?}, got {res:?}"
        );
    }

    // Integer counts succeed cleanly.
    let mut pow_ok = curvebook_doc::PartsOfWholeTable::new(1, 4).unwrap();
    for (r, v) in [40.0, 30.0, 20.0, 10.0].into_iter().enumerate() {
        pow_ok.data_sets[0].cells[r][0] = Cell::number(v);
    }
    let ds_ok = DataSheet::new("pow-int", "Counts", TableArchetype::PartsOfWhole(pow_ok)).unwrap();
    let mut doc_ok = ProjectDocument::new("pow-ok").unwrap();
    doc_ok.add_data_sheet(ds_ok.clone()).unwrap();
    let mc_ok = MonteCarloSpec {
        seed: 1,
        iterations: 10,
        downstream_result_sheet_id: None,
        tracked_scalars: Vec::new(),
        hit_rules: Vec::new(),
        exclude_flagged_fits: false,
    };
    let existing_ok = mc_result_sheet(&ds_ok.id, mc_ok);
    let out = run_monte_carlo_with_executor(&doc_ok, &existing_ok, &ds_ok, None, stub_descriptive_executor).unwrap();
    assert_eq!(out.status, ResultStatus::UpToDate);
}

#[test]
fn zero_retained_iterations_reports_failed_status_empty_hit_rate_and_first_error() {
    let (doc, source_ds, down_id) = fixture_with_downstream();

    // Case A: misspelled tracked scalar key -> 0 retained -> Failed status, empty hit rate.
    let mc_missing = MonteCarloSpec {
        seed: 7,
        iterations: 10,
        downstream_result_sheet_id: Some(down_id.clone()),
        tracked_scalars: vec![MonteCarloTrackedScalar {
            label: String::from("TypoMean"),
            result_sheet_id: Some(down_id.clone()),
            parameter_key: String::from("NonExistentKey"),
            data_set_index: Some(0),
        }],
        hit_rules: Vec::new(),
        exclude_flagged_fits: false,
    };
    let existing_missing = mc_result_sheet(&source_ds.id, mc_missing);
    let res_missing = run_monte_carlo_with_executor(&doc, &existing_missing, &source_ds, None, stub_descriptive_executor).unwrap();
    assert!(
        matches!(res_missing.status, ResultStatus::Failed { ref message, .. } if message.contains("NonExistentKey")),
        "expected Failed status naming missing scalar, got {:?}",
        res_missing.status
    );
    assert!(res_missing.lookup_scalar("HitRate", None).is_none());
    assert!(res_missing.lookup_scalar("HitRatePercent", None).is_none());
    let overview = res_missing.tabs.iter().find(|t| t.id == "mc-overview").unwrap();
    let prop_idx = overview.row_labels.iter().position(|l| l == "Hit rate (proportion)").unwrap();
    let pct_idx = overview.row_labels.iter().position(|l| l == "Hit rate (%)").unwrap();
    assert_eq!(overview.rows[prop_idx][0], curvebook_doc::ResultCell::Empty);
    assert_eq!(overview.rows[pct_idx][0], curvebook_doc::ResultCell::Empty);

    // Case B: downstream executor returns Failed error -> first failure message preserved.
    let mc_fail = MonteCarloSpec {
        seed: 7,
        iterations: 5,
        downstream_result_sheet_id: Some(down_id.clone()),
        tracked_scalars: tracked_mean(1, &down_id),
        hit_rules: Vec::new(),
        exclude_flagged_fits: false,
    };
    let existing_fail = mc_result_sheet(&source_ds.id, mc_fail);
    let res_fail = run_monte_carlo_with_executor(&doc, &existing_fail, &source_ds, None, |_scratch, _cid, _cancel| {
        Err(MonteCarloSheetError::Failed(String::from("singular Jacobian matrix")))
    })
    .unwrap();
    assert!(
        matches!(res_fail.status, ResultStatus::Failed { ref message, .. } if message.contains("singular Jacobian matrix")),
        "expected Failed status preserving first error, got {:?}",
        res_fail.status
    );
    assert!(
        res_fail.checklist.iter().any(|c| c.assumption == "Iteration completion rate" && c.explanation.contains("singular Jacobian matrix")),
        "checklist must report first failure message"
    );
}

#[test]
fn single_value_table_omits_simulated_sd_and_never_fabricates_zero() {
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 1).unwrap();
    col.data_sets[0].cells[0][0] = Cell::number(42.0);
    let ds = DataSheet::new("ds-one", "Single", TableArchetype::Column(col)).unwrap();
    let mut doc = ProjectDocument::new("mc-one").unwrap();
    doc.add_data_sheet(ds.clone()).unwrap();

    // Direct extraction of BuiltinSimSummary::Sd on 1-value table returns None, never Some(0.0).
    let sd_only = vec![crate::ResolvedTrackedScalar {
        label: String::from("Simulated SD"),
        target_sheet_id: None,
        parameter_key: String::from("Simulated SD"),
        data_set_index: None,
        tracked_group_key: None,
        builtin_fallback: Some(crate::BuiltinSimSummary::Sd),
    }];
    let extracted = crate::chain::extract_tracked_values(&doc, Some(&ds), &sd_only);
    assert_eq!(extracted, vec![None], "undefined SD for n=1 must be None, not Some(0.0)");

    // Full Monte Carlo without downstream sheet omits Simulated SD for a 1-value table and succeeds.
    let mc = MonteCarloSpec {
        seed: 11,
        iterations: 10,
        downstream_result_sheet_id: None,
        tracked_scalars: Vec::new(),
        hit_rules: Vec::new(),
        exclude_flagged_fits: false,
    };
    let existing = mc_result_sheet(&ds.id, mc);
    let res = run_monte_carlo_with_executor(&doc, &existing, &ds, None, stub_descriptive_executor).unwrap();
    assert_eq!(res.status, ResultStatus::UpToDate);
    let summary_all = res.tabs.iter().find(|t| t.id == "mc-summary-all").unwrap();
    assert!(!summary_all.row_labels.iter().any(|l| l == "Simulated SD"), "1-value table must omit Simulated SD");
    assert_eq!(res.lookup_scalar("Simulated Mean (All Mean)", None), Some(42.0));
}

#[test]
fn retained_flagged_fits_are_counted_in_overview_scalars_and_checklist() {
    let mut doc = ProjectDocument::new("mc-flagged").unwrap();
    let mut xy = curvebook_doc::XyTable::new(curvebook_doc::SubcolumnMode::Single, 1, 5).unwrap();
    for r in 0..5 {
        xy.x_cells[r][0] = Cell::number(r as f64);
        xy.data_sets[0].cells[r][0] = Cell::number((r + 1) as f64);
    }
    let src_id = SheetId::new("xy-src");
    let source_ds = DataSheet::new(src_id.clone(), "XY", TableArchetype::Xy(xy)).unwrap();
    doc.add_data_sheet(source_ds.clone()).unwrap();

    let fit_id = SheetId::new("res-nl");
    let fit_spec = AnalysisSpec::new(
        fit_id.clone(),
        src_id.clone(),
        AnalysisKind::NonlinearRegression(Box::new(curvebook_doc::NonlinearFitSpec::new("one_phase_decay"))),
    )
    .unwrap();
    doc.add_result_sheet(ResultSheet::new(fit_spec).unwrap()).unwrap();

    let mc = MonteCarloSpec {
        seed: 3,
        iterations: 10,
        downstream_result_sheet_id: Some(fit_id.clone()),
        tracked_scalars: vec![MonteCarloTrackedScalar {
            label: String::from("K"),
            result_sheet_id: Some(fit_id.clone()),
            parameter_key: String::from("K"),
            data_set_index: Some(0),
        }],
        hit_rules: Vec::new(),
        exclude_flagged_fits: false,
    };
    let existing = mc_result_sheet(&src_id, mc);
    let mut call_num = 0_usize;
    let res = run_monte_carlo_with_executor(&doc, &existing, &source_ds, None, |scratch, cid, _cancel| {
        call_num += 1;
        if let Some(rs) = scratch.result_sheet_mut(cid) {
            rs.scalars = vec![ResultScalarEntry { key: String::from("K"), data_set_index: Some(0), value: 1.0, units: None }];
            rs.fitted_curves = vec![curvebook_doc::FittedCurveOverlay {
                data_set_index: 0,
                equation_id: String::from("one_phase_decay"),
                converged: true,
                ambiguous: call_num.is_multiple_of(2),
                points: Vec::new(),
            }]
            .into();
            rs.status = ResultStatus::UpToDate;
            Ok(true)
        } else {
            Ok(false)
        }
    })
    .unwrap();

    assert_eq!(res.status, ResultStatus::UpToDate);
    assert_eq!(res.lookup_scalar("RetainedIterations", None), Some(10.0));
    assert_eq!(res.lookup_scalar("RetainedFlaggedIterations", None), Some(5.0));
    assert_eq!(res.lookup_scalar("ExcludedIterations", None), Some(0.0));
    let overview = res.tabs.iter().find(|t| t.id == "mc-overview").unwrap();
    let row_idx = overview.row_labels.iter().position(|l| l == "Retained flagged iterations (Flagged/Ambiguous/Unconverged)").unwrap();
    assert_eq!(overview.rows[row_idx][0].as_f64(), Some(5.0));
    assert!(
        res.checklist.iter().any(|c| c.assumption == "Retained flagged fits" && c.status == ChecklistStatus::Warn),
        "checklist must warn when retained flagged fits > 0"
    );
}

#[test]
fn only_transforms_that_combine_a_row_keep_the_columns_of_a_row_together() {
    let baseline = |baseline_kind| TransformAnalysisSpec::RemoveBaseline {
        baseline_columns: vec![0],
        operation: curvebook_doc::BaselineOperation::Difference,
        baseline_kind,
        retain_unselected_columns: false,
    };
    let sample = |stratify_column| TransformAnalysisSpec::RandomSample { seed: 1, sample_size: 4, stratify_column, proportional_allocation: false };
    for (transform, combines) in [
        (baseline(None), true),
        (baseline(Some(BaselineKind::ColumnsRowWise(vec![0]))), true),
        (baseline(Some(BaselineKind::PairedEveryOtherColumn)), true),
        (baseline(Some(BaselineKind::ColumnsMean(vec![0]))), false),
        (baseline(Some(BaselineKind::Constant(2.0))), false),
        (baseline(Some(BaselineKind::RowRangeMean { start_row: 0, end_row: 1 })), false),
        (TransformAnalysisSpec::Transpose { swap_row_and_column_titles: true }, true),
        (sample(Some(0)), true),
        (sample(None), false),
        (TransformAnalysisSpec::PruneRows { every_k_rows: 2, average_window: true }, false),
    ] {
        assert_eq!(transform_combines_row(&transform), combines, "{transform:?}");
    }
}

#[test]
fn monte_carlo_summary_and_wilson_hit_ci_match_statsmodels_oracle() {
    use curvebook_doc::{CiBound, ResultCell};
    use curvebook_math::ConfidenceLevel;
    use curvebook_testkit::oracle::{ActualValue, CaseFile};

    let oracles = CaseFile::from_json_str(
        "crates/monte-carlo/tests/oracles/monte_carlo_oracles.json",
        include_str!("../tests/oracles/monte_carlo_oracles.json"),
    )
    .expect("load monte_carlo_oracles.json");
    let case_id = "mc_summary_and_wilson_hit_ci_statsmodels";
    let case = oracles.case(case_id).expect("summary & wilson case");
    let samples = case.input_f64_vec(&oracles.file, "samples").expect("samples");
    let threshold = case.input_f64(&oracles.file, "threshold").expect("threshold");

    let (doc, source_ds, down_id) = fixture_with_downstream();
    let mc = MonteCarloSpec {
        seed: 101,
        iterations: samples.len(),
        downstream_result_sheet_id: Some(down_id.clone()),
        tracked_scalars: tracked_mean(1, &down_id),
        hit_rules: vec![MonteCarloHitRule { scalar_index: 0, op: MonteCarloHitOp::GreaterOrEqual, threshold, upper_threshold: None }],
        exclude_flagged_fits: false,
    };

    let run_at_conf = |conf: ConfidenceLevel| -> ResultSheet {
        let mut existing = mc_result_sheet(&source_ds.id, mc.clone());
        existing.analysis.confidence_level = conf;
        let mut idx = 0_usize;
        run_monte_carlo_with_executor(&doc, &existing, &source_ds, None, |scratch, cid, _cancel| {
            let val = samples.get(idx).copied().expect("sample index in bounds");
            idx += 1;
            if let Some(rs) = scratch.result_sheet_mut(cid) {
                rs.scalars = vec![ResultScalarEntry { key: String::from("Mean"), data_set_index: Some(0), value: val, units: None }];
                rs.status = ResultStatus::UpToDate;
                Ok(true)
            } else {
                Ok(false)
            }
        })
        .expect("run_monte_carlo_with_executor")
    };

    let res95 = run_at_conf(ConfidenceLevel::DEFAULT_95);
    let res99 = run_at_conf(ConfidenceLevel::PERCENT_99);
    assert_eq!(res95.status, ResultStatus::UpToDate);
    assert_eq!(res99.status, ResultStatus::UpToDate);

    let all_tab = res95.tabs.iter().find(|t| t.id == "mc-summary-all").expect("mc-summary-all");
    let all_row = all_tab.rows.first().expect("summary row 0");
    let cell_f64 = |col: usize| all_row.get(col).and_then(ResultCell::as_f64).expect("finite summary cell");
    assert_eq!(cell_f64(0), samples.len() as f64);

    let hits_tab = res95.tabs.iter().find(|t| t.id == "mc-summary-hits").expect("mc-summary-hits");
    let hits_mean = hits_tab.rows.first().and_then(|r| r.get(1)).and_then(ResultCell::as_f64).expect("hits mean");
    let not_hits_tab = res95.tabs.iter().find(|t| t.id == "mc-summary-not-hits").expect("mc-summary-not-hits");
    let not_hits_mean = not_hits_tab.rows.first().and_then(|r| r.get(1)).and_then(ResultCell::as_f64).expect("not hits mean");

    let extract_wilson_ci = |sheet: &ResultSheet, expected_label: &str| -> (f64, f64) {
        let ov = sheet.tabs.iter().find(|t| t.id == "mc-overview").expect("mc-overview");
        let row_idx = ov.row_labels.iter().position(|l| l == expected_label).expect("wilson CI row");
        match ov.rows.get(row_idx).and_then(|r| r.first()) {
            Some(ResultCell::ConfidenceInterval { lower: CiBound::Finite(lo), upper: CiBound::Finite(hi) }) => (*lo, *hi),
            other => panic!("expected finite ConfidenceInterval for `{expected_label}`, got {other:?}"),
        }
    };
    let (lo95, hi95) = extract_wilson_ci(&res95, "95% CI (Wilson) for Hit rate (%)");
    let (lo99, hi99) = extract_wilson_ci(&res99, "99% CI (Wilson) for Hit rate (%)");

    let hits = res95.lookup_scalar("Hits", None).expect("Hits") as i64;
    let not_hits = res95.lookup_scalar("NotHits", None).expect("NotHits") as i64;
    let hit_rate = res95.lookup_scalar("HitRate", None).expect("HitRate");
    let hit_rate_pct = res95.lookup_scalar("HitRatePercent", None).expect("HitRatePercent");

    oracles.assert_case(
        case_id,
        &[
            ("all_mean", ActualValue::from(cell_f64(1))),
            ("all_sd", ActualValue::from(cell_f64(2))),
            ("all_sem", ActualValue::from(cell_f64(3))),
            ("all_median", ActualValue::from(cell_f64(4))),
            ("all_q1", ActualValue::from(cell_f64(5))),
            ("all_q3", ActualValue::from(cell_f64(6))),
            ("all_iqr", ActualValue::from(cell_f64(7))),
            ("all_min", ActualValue::from(cell_f64(8))),
            ("all_max", ActualValue::from(cell_f64(9))),
            ("all_p025", ActualValue::from(cell_f64(10))),
            ("all_p975", ActualValue::from(cell_f64(11))),
            ("hits", ActualValue::from(hits)),
            ("not_hits", ActualValue::from(not_hits)),
            ("hit_rate", ActualValue::from(hit_rate)),
            ("hit_rate_pct", ActualValue::from(hit_rate_pct)),
            ("hits_mean", ActualValue::from(hits_mean)),
            ("not_hits_mean", ActualValue::from(not_hits_mean)),
            ("wilson_95_lower_pct", ActualValue::from(lo95)),
            ("wilson_95_upper_pct", ActualValue::from(hi95)),
            ("wilson_99_lower_pct", ActualValue::from(lo99)),
            ("wilson_99_upper_pct", ActualValue::from(hi99)),
        ],
    );
}

#[test]
fn monte_carlo_binomial_and_multinomial_resampling_match_scipy_oracle() {
    use curvebook_testkit::oracle::{ActualValue, CaseFile};

    let oracles = CaseFile::from_json_str(
        "crates/monte-carlo/tests/oracles/monte_carlo_oracles.json",
        include_str!("../tests/oracles/monte_carlo_oracles.json"),
    )
    .expect("load monte_carlo_oracles.json");
    let case_id = "mc_binomial_btpe_and_multinomial_moments_scipy";
    let case = oracles.case(case_id).expect("binomial/multinomial case");

    let small_n = case.input_f64(&oracles.file, "binom_small_n").expect("binom_small_n") as u64;
    let small_p = case.input_f64(&oracles.file, "binom_small_p").expect("binom_small_p");
    let btpe_n = case.input_f64(&oracles.file, "binom_btpe_n").expect("binom_btpe_n") as u64;
    let btpe_p = case.input_f64(&oracles.file, "binom_btpe_p").expect("binom_btpe_p");
    let mn_n = case.input_f64(&oracles.file, "multinomial_n").expect("multinomial_n");
    let mn_counts = case.input_f64_vec(&oracles.file, "multinomial_counts").expect("multinomial_counts");
    let binom_draws = case.setting_value(&oracles.file, "binom_draws").expect("binom_draws").as_u64().expect("u64") as usize;
    let mn_seeds = case.setting_value(&oracles.file, "multinomial_seeds").expect("multinomial_seeds").as_u64().expect("u64");

    let mut rng = curvebook_math::DeterministicRng::from_seed(202_612);

    // 1. Small-np binomial (n=20, p=0.15): empirical mean, variance, and PMF over k=0..=6.
    let mut small_mean = 0.0_f64;
    let mut small_m2 = 0.0_f64;
    let mut pmf_counts = [0_usize; 7];
    for i in 1..=binom_draws {
        let x = crate::resample::sample_binomial(&mut rng, small_n, small_p);
        assert!(x <= small_n);
        if let Some(slot) = pmf_counts.get_mut(x as usize) {
            *slot += 1;
        }
        let xf = x as f64;
        let delta = xf - small_mean;
        small_mean += delta / (i as f64);
        small_m2 += delta * (xf - small_mean);
    }
    let small_var = small_m2 / ((binom_draws - 1) as f64);
    let small_pmf: Vec<f64> = pmf_counts.iter().map(|&c| (c as f64) / (binom_draws as f64)).collect();

    // 2. BTPE regime binomial (n=1000, p=0.37): empirical mean and variance over 40,000 draws.
    let mut btpe_mean = 0.0_f64;
    let mut btpe_m2 = 0.0_f64;
    for i in 1..=binom_draws {
        let x = crate::resample::sample_binomial(&mut rng, btpe_n, btpe_p);
        assert!(x <= btpe_n);
        let xf = x as f64;
        let delta = xf - btpe_mean;
        btpe_mean += delta / (i as f64);
        btpe_m2 += delta * (xf - btpe_mean);
    }
    let btpe_var = btpe_m2 / ((binom_draws - 1) as f64);

    // 3. Multinomial resampling via `bootstrap_resample_datasheet` on a 4-dataset x 1-row ContingencyTable.
    let k = mn_counts.len();
    let mut ct = curvebook_doc::ContingencyTable::new(k, 1).expect("4x1 contingency table");
    for (col_idx, &cnt) in mn_counts.iter().enumerate() {
        if let Some(cell) = ct.data_sets.get_mut(col_idx).and_then(|c| c.cells.first_mut()).and_then(|r| r.first_mut()) {
            *cell = Cell::number(cnt);
        }
    }
    let ct_sheet = DataSheet::new("ct-mn-oracle", "Multinomial Oracle", TableArchetype::Contingency(ct)).expect("sheet");
    let design = BootstrapDesignContext { column_paired: false, grouped_rm: RepeatedMeasuresDesign::None };

    let mut mn_means = vec![0.0_f64; k];
    let mut mn_m2 = vec![0.0_f64; k];
    for seed in 1..=mn_seeds {
        let boot = crate::resample::bootstrap_resample_datasheet(&ct_sheet, design, seed, None).expect("bootstrap contingency");
        let TableArchetype::Contingency(res) = &boot.archetype else {
            panic!("expected Contingency archetype");
        };
        let mut total = 0.0_f64;
        for col_idx in 0..k {
            let v = res
                .data_sets
                .get(col_idx)
                .and_then(|c| c.cells.first())
                .and_then(|r| r.first())
                .and_then(Cell::active_number)
                .expect("active resampled count");
            total += v;
            if let (Some(mean_slot), Some(m2_slot)) = (mn_means.get_mut(col_idx), mn_m2.get_mut(col_idx)) {
                let delta = v - *mean_slot;
                *mean_slot += delta / (seed as f64);
                *m2_slot += delta * (v - *mean_slot);
            }
        }
        assert_eq!(total, mn_n, "multinomial resample must conserve total count for seed {seed}");
    }
    let mn_vars: Vec<f64> = mn_m2.into_iter().map(|m2| m2 / ((mn_seeds - 1) as f64)).collect();

    oracles.assert_case(
        case_id,
        &[
            ("binom_small_mean", ActualValue::from(small_mean)),
            ("binom_small_var", ActualValue::from(small_var)),
            ("binom_small_pmf_0_to_6", ActualValue::from(small_pmf)),
            ("binom_btpe_mean", ActualValue::from(btpe_mean)),
            ("binom_btpe_var", ActualValue::from(btpe_var)),
            ("multinomial_means", ActualValue::from(mn_means)),
            ("multinomial_vars", ActualValue::from(mn_vars)),
        ],
    );
}

#[test]
fn mv_bootstrap_pins_entry_order_and_tracks_group_identity_when_a_group_drops_out() {
    let mut doc = ProjectDocument::new("mc-mv-group-id").unwrap();
    // 2 groups ("Vehicle" with mean Y=10, "Drug" with mean Y=100), 2 rows per group so some
    // bootstrap draws flip row 0 to "Drug" and some draws omit "Vehicle" or "Drug" altogether.
    let mut mv = curvebook_doc::MultipleVariablesTable::new(3, 4).unwrap();
    mv.variables[0].title = String::from("Group");
    mv.variables[0].lock_role(curvebook_doc::VariableRole::Categorical);
    mv.variables[0].level_order = curvebook_doc::LevelOrderSpec { order: curvebook_doc::LevelOrderKind::EntryOrder, reversed: false };
    mv.variables[1].title = String::from("Dose");
    mv.variables[2].title = String::from("Response");
    for (r, (grp, x, y)) in [("Vehicle", 1.0, 10.0), ("Vehicle", 2.0, 10.0), ("Drug", 1.0, 100.0), ("Drug", 2.0, 100.0)].into_iter().enumerate() {
        mv.variables[0].cells[r] = Cell::text(grp);
        mv.variables[1].cells[r] = Cell::number(x);
        mv.variables[2].cells[r] = Cell::number(y);
    }
    let src_id = SheetId::new("mv-src");
    let source_ds = DataSheet::new(src_id.clone(), "MV", TableArchetype::MultipleVariables(mv)).unwrap();
    doc.add_data_sheet(source_ds.clone()).unwrap();

    // Direct resample check: EntryOrder must be pinned to Explicit(["Vehicle", "Drug"]).
    let boot =
        bootstrap_resample_datasheet(&source_ds, BootstrapDesignContext { column_paired: false, grouped_rm: RepeatedMeasuresDesign::None }, 7, None)
            .unwrap();
    let TableArchetype::MultipleVariables(ref bmv) = boot.archetype else {
        panic!("expected MV");
    };
    assert_eq!(
        bmv.variables[0].level_order,
        curvebook_doc::LevelOrderSpec {
            order: curvebook_doc::LevelOrderKind::Explicit(vec![String::from("Vehicle"), String::from("Drug")]),
            reversed: false,
        }
    );

    let fit_id = SheetId::new("res-mv-fit");
    let mut nl = curvebook_doc::NonlinearFitSpec::new("one_phase_decay");
    nl.mv_group_columns = vec![0];
    nl.mv_x_columns = vec![1];
    nl.mv_y_columns = vec![2];
    let fit_spec = AnalysisSpec::new(fit_id.clone(), src_id.clone(), AnalysisKind::NonlinearRegression(Box::new(nl))).unwrap();
    doc.add_result_sheet(ResultSheet::new(fit_spec).unwrap()).unwrap();

    // Track ONLY group index 1 ("Drug", true mean = 100.0) across 40 iterations.
    let mc_drug = MonteCarloSpec {
        seed: 19,
        iterations: 40,
        downstream_result_sheet_id: Some(fit_id.clone()),
        tracked_scalars: vec![MonteCarloTrackedScalar {
            label: String::from("Drug Y"),
            result_sheet_id: Some(fit_id.clone()),
            parameter_key: String::from("MeanY"),
            data_set_index: Some(1),
        }],
        hit_rules: Vec::new(),
        exclude_flagged_fits: false,
    };
    let existing = mc_result_sheet(&src_id, mc_drug);
    let mut saw_vehicle_dropout_shift = false;
    let res_drug = run_monte_carlo_with_executor(&doc, &existing, &source_ds, None, |scratch, cid, _cancel| {
        let Some(TableArchetype::MultipleVariables(smv)) = scratch.data_sheet(&src_id).map(|ds| &ds.archetype) else {
            return Ok(false);
        };
        let ordered = smv.variables[0].ordered_levels();
        let active_levels: Vec<String> = ordered.into_iter().filter(|l| l.included_count > 0).map(|l| l.level).collect();
        if active_levels == vec![String::from("Drug")] {
            saw_vehicle_dropout_shift = true;
        }
        // Emit compacted group-indexed scalars just like real MV NonlinearRegression:
        // index 0 is the first active group, index 1 is the second active group.
        let mut scalars = Vec::new();
        for (idx, lvl) in active_levels.iter().enumerate() {
            let val = if lvl == "Vehicle" { 10.0 } else { 100.0 };
            scalars.push(ResultScalarEntry { key: String::from("MeanY"), data_set_index: Some(idx), value: val, units: None });
        }
        if let Some(rs) = scratch.result_sheet_mut(cid) {
            rs.scalars = scalars;
            rs.status = ResultStatus::UpToDate;
            Ok(true)
        } else {
            Ok(false)
        }
    })
    .unwrap();

    assert!(saw_vehicle_dropout_shift, "test should exercise at least one draw where Vehicle drops out and Drug shifts to index 0");
    // Every retained Drug draw must equal 100.0 (never contaminated by Vehicle=10.0), and draws where
    // Drug is absent must be counted as MissingScalar rather than reading Vehicle at index 0.
    assert_eq!(res_drug.lookup_scalar("Drug Y (All Mean)", None), Some(100.0));
    assert_eq!(res_drug.lookup_scalar("Drug Y (All SD)", None), Some(0.0));
    assert_eq!(res_drug.lookup_scalar("Drug Y (All Median)", None), Some(100.0));
    assert_eq!(res_drug.lookup_scalar("FailedIterations", None), Some(0.0));
    assert!(
        res_drug.lookup_scalar("RetainedIterations", None).unwrap_or(40.0) < 40.0,
        "draws missing Drug must be excluded as MissingScalar rather than reading Vehicle"
    );

    // Also track group index 0 ("Vehicle", true mean = 10.0): draws missing Vehicle must NEVER
    // silently read Drug (100.0) after compaction to index 0!
    let mc_veh = MonteCarloSpec {
        seed: 19,
        iterations: 40,
        downstream_result_sheet_id: Some(fit_id.clone()),
        tracked_scalars: vec![MonteCarloTrackedScalar {
            label: String::from("Vehicle Y"),
            result_sheet_id: Some(fit_id.clone()),
            parameter_key: String::from("MeanY"),
            data_set_index: Some(0),
        }],
        hit_rules: Vec::new(),
        exclude_flagged_fits: false,
    };
    let existing_veh = mc_result_sheet(&src_id, mc_veh);
    let res_veh = run_monte_carlo_with_executor(&doc, &existing_veh, &source_ds, None, |scratch, cid, _cancel| {
        let Some(TableArchetype::MultipleVariables(smv)) = scratch.data_sheet(&src_id).map(|ds| &ds.archetype) else {
            return Ok(false);
        };
        let active_levels: Vec<String> = smv.variables[0].ordered_levels().into_iter().filter(|l| l.included_count > 0).map(|l| l.level).collect();
        let scalars: Vec<_> = active_levels
            .iter()
            .enumerate()
            .map(|(idx, lvl)| ResultScalarEntry {
                key: String::from("MeanY"),
                data_set_index: Some(idx),
                value: if lvl == "Vehicle" { 10.0 } else { 100.0 },
                units: None,
            })
            .collect();
        if let Some(rs) = scratch.result_sheet_mut(cid) {
            rs.scalars = scalars;
            rs.status = ResultStatus::UpToDate;
            Ok(true)
        } else {
            Ok(false)
        }
    })
    .unwrap();
    assert_eq!(res_veh.lookup_scalar("Vehicle Y (All Mean)", None), Some(10.0));
    assert_eq!(res_veh.lookup_scalar("Vehicle Y (All SD)", None), Some(0.0));
    assert_eq!(res_veh.lookup_scalar("Vehicle Y (All Median)", None), Some(10.0));
    assert_eq!(res_veh.lookup_scalar("FailedIterations", None), Some(0.0));
    assert!(res_veh.lookup_scalar("RetainedIterations", None).unwrap_or(40.0) < 40.0);
}

#[test]
fn f43_mv_curve_selected_unindexed_ds_suffix_and_ancova_factorial_scratch_pinning() {
    let mut doc = ProjectDocument::new("mc-f43").unwrap();
    let mut mv = curvebook_doc::MultipleVariablesTable::new(4, 4).unwrap();
    mv.variables[0].title = String::from("Group");
    mv.variables[0].lock_role(curvebook_doc::VariableRole::Categorical);
    mv.variables[0].level_order = curvebook_doc::LevelOrderSpec { order: curvebook_doc::LevelOrderKind::EntryOrder, reversed: false };
    mv.variables[1].title = String::from("X");
    mv.variables[2].title = String::from("Y");
    mv.variables[3].title = String::from("FactorB");
    mv.variables[3].lock_role(curvebook_doc::VariableRole::Categorical);
    for (r, (grp, x, y, fb)) in
        [("Vehicle", 1.0, 10.0, "Low"), ("Vehicle", 2.0, 10.0, "High"), ("Drug", 1.0, 100.0, "Low"), ("Drug", 2.0, 100.0, "High")]
            .into_iter()
            .enumerate()
    {
        mv.variables[0].cells[r] = Cell::text(grp);
        mv.variables[1].cells[r] = Cell::number(x);
        mv.variables[2].cells[r] = Cell::number(y);
        mv.variables[3].cells[r] = Cell::text(fb);
    }
    let src_id = SheetId::new("mv-f43-src");
    let source_ds = DataSheet::new(src_id.clone(), "MV F43", TableArchetype::MultipleVariables(mv)).unwrap();
    doc.add_data_sheet(source_ds.clone()).unwrap();

    // (a) Curve-indexed `selected_data_sets: [1]` on MV NL fit must NOT misread 1 as an MV column index.
    let fit_id = SheetId::new("res-mv-nl-curve");
    let mut nl = curvebook_doc::NonlinearFitSpec::new("straight_line");
    nl.mv_group_columns = vec![0];
    nl.mv_x_columns = vec![1];
    nl.mv_y_columns = vec![2];
    let mut fit_spec = AnalysisSpec::new(fit_id.clone(), src_id.clone(), AnalysisKind::NonlinearRegression(Box::new(nl))).unwrap();
    fit_spec.selected_data_sets = vec![1];
    let mut fit_rs = ResultSheet::new(fit_spec).unwrap();
    fit_rs.scalars = vec![
        ResultScalarEntry { key: String::from("Slope"), data_set_index: Some(0), value: 10.0, units: None },
        ResultScalarEntry { key: String::from("Slope"), data_set_index: Some(1), value: 100.0, units: None },
        ResultScalarEntry { key: String::from("GlobalP"), data_set_index: None, value: 0.05, units: None },
    ];
    fit_rs.status = ResultStatus::UpToDate;
    doc.add_result_sheet(fit_rs).unwrap();

    // (b) MV FactorialAnova & Ancova get baseline `level_numbering` seeded in scratch doc when empty.
    let anc_id = SheetId::new("res-mv-anc");
    let anc_spec = AnalysisSpec::new(
        anc_id.clone(),
        src_id.clone(),
        AnalysisKind::Ancova(curvebook_doc::AncovaSpec {
            response_column: 2,
            group_column: 0,
            covariate_columns: vec![1],
            multiplicity: curvebook_doc::MultiplicitySpec {
                method: curvebook_doc::MultiplicityMethod::Bonferroni,
                control_column: Some(0),
                ..Default::default()
            },
            ..Default::default()
        }),
    )
    .unwrap();
    doc.add_result_sheet(ResultSheet::new(anc_spec).unwrap()).unwrap();

    let fac_id = SheetId::new("res-mv-fac");
    let fac_spec = AnalysisSpec::new(
        fac_id.clone(),
        src_id.clone(),
        AnalysisKind::FactorialAnova(curvebook_doc::FactorialAnovaSpec {
            multifactor_columns: vec![0, 3],
            response_column: Some(2),
            control_factor: Some(0),
            multiplicity: curvebook_doc::MultiplicitySpec {
                method: curvebook_doc::MultiplicityMethod::Bonferroni,
                control_column: Some(0),
                ..Default::default()
            },
            ..Default::default()
        }),
    )
    .unwrap();
    doc.add_result_sheet(ResultSheet::new(fac_spec).unwrap()).unwrap();

    let chain_set: std::collections::HashSet<SheetId> = [fit_id.clone(), anc_id.clone(), fac_id.clone()].into_iter().collect();
    let ordered = vec![fit_id.clone(), anc_id.clone(), fac_id.clone()];
    let scratch = crate::chain::assemble_scratch_doc(&doc, &src_id, &chain_set, &ordered).unwrap();
    assert_eq!(
        scratch.result_sheet(&anc_id).unwrap().analysis.level_numbering.first().unwrap().levels,
        vec![vec![String::from("Vehicle")], vec![String::from("Drug")]]
    );
    assert_eq!(scratch.result_sheet(&fac_id).unwrap().analysis.level_numbering.len(), 2);
    assert_eq!(
        scratch.result_sheet(&fac_id).unwrap().analysis.level_numbering[0].levels,
        vec![vec![String::from("Vehicle")], vec![String::from("Drug")]]
    );
    assert_eq!(
        scratch.result_sheet(&fac_id).unwrap().analysis.level_numbering[1].levels,
        vec![vec![String::from("Low")], vec![String::from("High")]]
    );

    // (c) Track unindexed `Slope` (resolves to baseline group 0 = Vehicle = 10.0), `[DS2]` key
    // `Slope [DS2]` (resolves to baseline group 1 = Drug = 100.0), and global `GlobalP` (= 0.05).
    let mc = MonteCarloSpec {
        seed: 23,
        iterations: 40,
        downstream_result_sheet_id: Some(fit_id.clone()),
        tracked_scalars: vec![
            MonteCarloTrackedScalar {
                label: String::from("Unindexed Vehicle"),
                result_sheet_id: Some(fit_id.clone()),
                parameter_key: String::from("Slope"),
                data_set_index: None,
            },
            MonteCarloTrackedScalar {
                label: String::from("DS2 Drug"),
                result_sheet_id: Some(fit_id.clone()),
                parameter_key: String::from("Slope [DS2]"),
                data_set_index: None,
            },
            MonteCarloTrackedScalar {
                label: String::from("GlobalP"),
                result_sheet_id: Some(fit_id.clone()),
                parameter_key: String::from("GlobalP"),
                data_set_index: None,
            },
        ],
        hit_rules: Vec::new(),
        exclude_flagged_fits: false,
    };
    let existing = mc_result_sheet(&src_id, mc);
    let res = run_monte_carlo_with_executor(&doc, &existing, &source_ds, None, |sc, cid, _cancel| {
        let Some(TableArchetype::MultipleVariables(smv)) = sc.data_sheet(&src_id).map(|ds| &ds.archetype) else {
            return Ok(false);
        };
        let active_levels: Vec<String> = smv.variables[0].ordered_levels().into_iter().filter(|l| l.included_count > 0).map(|l| l.level).collect();
        let mut scalars: Vec<_> = active_levels
            .iter()
            .enumerate()
            .map(|(idx, lvl)| ResultScalarEntry {
                key: String::from("Slope"),
                data_set_index: Some(idx),
                value: if lvl == "Vehicle" { 10.0 } else { 100.0 },
                units: None,
            })
            .collect();
        scalars.push(ResultScalarEntry { key: String::from("GlobalP"), data_set_index: None, value: 0.05, units: None });
        if let Some(rs) = sc.result_sheet_mut(cid) {
            rs.scalars = scalars;
            rs.status = ResultStatus::UpToDate;
            Ok(true)
        } else {
            Ok(false)
        }
    })
    .unwrap();

    // Every retained draw must have exact Vehicle=10, Drug=100, GlobalP=0.05 with zero cross-group contamination.
    assert_eq!(res.lookup_scalar("Unindexed Vehicle (All Mean)", None), Some(10.0));
    assert_eq!(res.lookup_scalar("Unindexed Vehicle (All SD)", None), Some(0.0));
    assert_eq!(res.lookup_scalar("DS2 Drug (All Mean)", None), Some(100.0));
    assert_eq!(res.lookup_scalar("DS2 Drug (All SD)", None), Some(0.0));
    assert_eq!(res.lookup_scalar("GlobalP (All Mean)", None), Some(0.05));
    assert!(res.lookup_scalar("RetainedIterations", None).unwrap_or(40.0) < 40.0);
}

#[test]
fn f56_factorial_scratch_numbering_keeps_all_excluded_leading_level() {
    use curvebook_doc::{MultipleVariablesTable, VariableRole};
    let mut mv = MultipleVariablesTable::new(2, 3).unwrap();
    mv.variables[0].title = String::from("Group");
    mv.variables[0].lock_role(VariableRole::Categorical);
    mv.variables[1].title = String::from("Y");
    mv.variables[0].cells[0] = Cell { value: curvebook_doc::CellValue::Text(String::from("OldExcl")), excluded: true };
    mv.variables[0].cells[1] = Cell::text("Vehicle");
    mv.variables[0].cells[2] = Cell::text("Drug");
    for r in 0..3 {
        mv.variables[1].cells[r] = Cell::number(10.0 + r as f64);
    }
    let src_id = SheetId::new("f56-mv");
    let fac_id = SheetId::new("f56-fac");
    let mut doc = ProjectDocument::new("F56").unwrap();
    doc.add_data_sheet(DataSheet::new(src_id.clone(), "MV", TableArchetype::MultipleVariables(mv)).unwrap()).unwrap();
    let fac_spec = AnalysisSpec::new(
        fac_id.clone(),
        src_id.clone(),
        AnalysisKind::FactorialAnova(curvebook_doc::FactorialAnovaSpec {
            multifactor_columns: vec![0],
            response_column: Some(1),
            control_factor: Some(0),
            multiplicity: curvebook_doc::MultiplicitySpec {
                method: curvebook_doc::MultiplicityMethod::Bonferroni,
                control_column: Some(1),
                ..Default::default()
            },
            ..Default::default()
        }),
    )
    .unwrap();
    doc.add_result_sheet(ResultSheet::new(fac_spec).unwrap()).unwrap();
    let chain_set: std::collections::HashSet<SheetId> = [fac_id.clone()].into_iter().collect();
    let scratch = crate::chain::assemble_scratch_doc(&doc, &src_id, &chain_set, std::slice::from_ref(&fac_id)).unwrap();
    assert_eq!(
        scratch.result_sheet(&fac_id).unwrap().analysis.level_numbering[0].levels,
        vec![vec![String::from("OldExcl")], vec![String::from("Vehicle")], vec![String::from("Drug")]]
    );
}
