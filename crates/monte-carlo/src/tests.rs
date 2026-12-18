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
        let existing = mc_result_sheet(&source_ds.id, mc);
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
    let existing = mc_result_sheet(&source_ds.id, mc);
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
