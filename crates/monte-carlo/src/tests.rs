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
    // HV-585: 1e-200 must not underflow SD/SEM to 0; 1e200 and +-1e308 must not leak +Inf/NaN into scalars/tabs.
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
        label: String::from("ExtremeMean"),
        builtin_fallback: None,
    }];
    let samples = vec![vec![-1.5e308, 1.5e308]];
    let counts =
        crate::MonteCarloCounts { requested: 2, completed: 2, retained: 2, excluded_flagged: 0, failed: 0, missing_scalar: 0, hits: 2, not_hits: 0 };
    let sheet = crate::report::build_monte_carlo_result_sheet(crate::report::MonteCarloSummaryInput {
        existing: &existing,
        mc: &mc,
        bootstrap_unit: None,
        tracked: &tracked,
        exclude_flagged: false,
        counts: &counts,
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
    // HV-586: rare event p = 1e-17, n = 1e18 (np = 10) must not collapse to 0 due to (1.0 - p) rounding to 1.0.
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

    // HV-587(a): weights summing past f64::MAX ([1e308, 1e308]) must split ~50/50 instead of dumping 100% into last cell.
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

    // HV-587(b): wide dynamic range [1e16, 1e4, 1e4] must preserve balanced 50/50 conditional split across trailing categories.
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
    // HV-080: n > i64::MAX must never overflow/wrap signed arithmetic in BTPE, and draws must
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
    // HV-083: Single-pass cached DistSummary extraction for builtin Mean/SD/Median and precomputed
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
            builtin_fallback: Some(crate::BuiltinSimSummary::Mean),
        },
        crate::ResolvedTrackedScalar {
            label: String::from("SD"),
            target_sheet_id: None,
            parameter_key: String::from("SD"),
            data_set_index: None,
            builtin_fallback: Some(crate::BuiltinSimSummary::Sd),
        },
        crate::ResolvedTrackedScalar {
            label: String::from("Median"),
            target_sheet_id: None,
            parameter_key: String::from("Median"),
            data_set_index: None,
            builtin_fallback: Some(crate::BuiltinSimSummary::Median),
        },
    ];
    let vals = crate::chain::extract_tracked_values(&scratch, Some(&sim_ds), &tracked);
    assert!((vals[0].unwrap() - 8.0).abs() < 1e-12);
    assert!((vals[1].unwrap() - 7.071_067_811_865_475_5).abs() < 1e-10);
    assert!((vals[2].unwrap() - 6.0).abs() < 1e-12);

    // Build report with Hits and Not Hits partitions and verify tab/scalar parity.
    let mc = MonteCarloSpec::default();
    let spec = AnalysisSpec::new("mc-par", "sim-cache", AnalysisKind::MonteCarloSimulation(mc.clone())).unwrap();
    let existing = ResultSheet::new(spec).unwrap();
    let counts =
        crate::MonteCarloCounts { requested: 4, completed: 4, retained: 4, excluded_flagged: 0, failed: 0, missing_scalar: 0, hits: 2, not_hits: 2 };
    let single_tracked = vec![tracked[0].clone()];
    let sheet = crate::report::build_monte_carlo_result_sheet(crate::report::MonteCarloSummaryInput {
        existing: &existing,
        mc: &mc,
        bootstrap_unit: None,
        tracked: &single_tracked,
        exclude_flagged: false,
        counts: &counts,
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
