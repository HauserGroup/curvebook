//! Transform operations (math, normalize, remove-baseline, prune, transpose, select), curve
//! calculus/smoothing, import-link placement & budgets, and simulation/randomization regressions.

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, BaselineOperation, Cell, CellCoord, CellValue, CiBound, DocError, ErrorPropagationMode, GroupedTable, HookSource,
    ImportFilterSpec, ImportLinkSpec, ImportPlacementSpec, InternalLinkKind, LinkSource, MathTransformPreset, NormalizeAnchor, PlacementMode,
    ResultCell, ResultScalarEntry, ResultSheet, ResultStatus, ResultTab, ResultTabKind, SequenceProgression, SheetCellRange, SheetId,
    SimulationNoise, SubcolumnMode, SurvivalStatus, TableArchetype, TableKind, TransformAnalysisSpec, VariableRole, VariableSource, XColumnMode,
    XyTable,
};
use curvebook_testkit::assert_approx_eq;
use curvebook_transform::{
    AllocationScheme, AucOptions, BaselineKind, CurveSheetOp, DerivativeOrder, DistributionSimulationConfig, GroupAllocationWeight,
    ImportSourcePayload, MathTransformOp, PruneMethod, RowSampleConfig, SelectRule, SimulatedColumnSpec, SimulatedDistribution, SmoothMethod,
    SubjectRandomizationConfig, TargetArchetypeKind, TidyColumnMapping, TransformContext, TransformError, XySimulationSpec,
    apply_curve_calculus_to_sheet, apply_import_link_pipeline, compute_auc, evaluate_calculated_variables, evaluate_equation,
    execute_analysis_transform, execute_math_op, execute_math_transform, execute_normalize, execute_prune, execute_remove_baseline_kind,
    execute_select, execute_transform, execute_transpose, import::MAX_IMPORT_CELLS, pivot_tidy_long_to_datasheet, random_sample_rows,
    randomize_subjects_to_groups, sample_row_indices, simulate_distribution_columns, simulate_xy_sheet, smooth_xy,
};

use crate::common::{
    SubExp, add_excl, as_col, as_col_mut, as_grouped, as_mv, as_survival, as_xy, assert_approx, assert_cells_3, clipboard_spec, col_empty, col_nums,
    col_sheet, contingency_sheet, empty, excl, excl_txt, grouped_sheet, import_csv, info_with_numbers, mv_empty, mv_sheet, mv_sheet_roles, mv_table,
    num, result_sheet_with_tab, sheet, str_vec, survival_sheet, txt, xy_3sub_clean, xy_opt, xy_single,
};

fn assert_seed_summary_cell(summary_rows: &[Vec<ResultCell>], row_labels: &[String], expected_seed: u64) {
    let idx = row_labels.iter().position(|label| label == "Seed").expect("summary tab must include a Seed row");
    assert_eq!(summary_rows.get(idx).map(Vec::as_slice), Some([ResultCell::Text(expected_seed.to_string())].as_slice()));
}

fn mean_and_sd(values: &[f64]) -> (f64, f64) {
    let (mut n, mut mean, mut m2) = (0.0_f64, 0.0_f64, 0.0_f64);
    for &x in values {
        n += 1.0;
        let delta = x - mean;
        mean += delta / n;
        m2 += delta * (x - mean);
    }
    (mean, (m2 / (n - 1.0)).sqrt())
}

#[test]
fn r1_s04_05_place_grid_grows_columns_across_overwrite_insert_and_append_rows() {
    for (mode, row_offset) in [(PlacementMode::Overwrite, 0), (PlacementMode::InsertRows, 0), (PlacementMode::AppendRows, 2)] {
        let mut target = col_empty("grow", 2, 2);
        let _ = (mode == PlacementMode::AppendRows).then(|| target.set_cell(CellCoord::new(1, 0, 0), Cell::number(1.0)).unwrap());
        let report =
            import_csv(&mut target, "10,20,30,40\n11,21,31,41\n", &clipboard_spec(mode, CellCoord::new(0, 0, 0), ImportFilterSpec::default()))
                .unwrap();
        assert_eq!((report.cols_placed, target.archetype.column_count()), (4, 4), "expected 4 columns under {mode:?}");
        let col = as_col(&target);
        assert_approx(col.data_sets[3].cells[row_offset][0].active_number().unwrap(), 40.0, 1e-12);
        assert_approx(col.data_sets[3].cells[row_offset + 1][0].active_number().unwrap(), 41.0, 1e-12);
    }
}

#[test]
fn r1_s04_06_insert_rows_shifts_existing_data_x_times_titles_and_spacing() {
    let spec = clipboard_spec(PlacementMode::InsertRows, CellCoord::new(1, 0, 0), ImportFilterSpec::default());

    let mut xy_sheet = xy_single("xy-ins", &[10.0, 20.0, 30.0], &[&[1.0, 2.0, 3.0]]);
    if let TableArchetype::Xy(xy) = &mut xy_sheet.archetype {
        xy.row_titles = vec![String::from("R0"), String::from("R1"), String::from("R2")];
        xy.row_titles_expanded = true;
    }
    import_csv(&mut xy_sheet, "99\n100\n", &spec).unwrap();
    let after_xy = as_xy(&xy_sheet);
    assert_eq!(after_xy.row_count(), 5);
    assert_eq!(after_xy.row_titles, vec!["R0", "", "", "R1", "R2"]);
    assert_eq!((0..5).map(|r| after_xy.x_cells[r][0].active_number()).collect::<Vec<_>>(), vec![Some(10.0), None, None, Some(20.0), Some(30.0)]);
    assert_eq!(after_xy.data_sets[0].cells[1][0].active_number(), Some(99.0));
    assert_eq!(after_xy.data_sets[0].cells[3][0].active_number(), Some(2.0));

    // Survival.times and Grouped.row_numeric_spacing also shift on InsertRows.
    let mut srv_sheet = survival_sheet("srv", "", "", &[(5.0, 1.0), (15.0, 0.0)]);
    import_csv(&mut srv_sheet, "1\n", &spec).unwrap();
    let after_srv = as_survival(&srv_sheet);
    assert_eq!(after_srv.times.iter().map(Cell::active_number).collect::<Vec<_>>(), vec![Some(5.0), None, Some(15.0)]);
    assert_eq!(after_srv.cohorts[0].cells[2][0].active_number(), Some(0.0));

    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(2), 1, 2).unwrap();
    grp.row_numeric_spacing = Some(vec![Some(1.0), Some(2.0)]);
    grp.data_sets[0].cells = vec![vec![num(10.0), num(11.0)], vec![num(20.0), num(21.0)]].into();
    let mut grp_sheet = sheet("grp", TableArchetype::Grouped(grp));
    import_csv(&mut grp_sheet, "15,16\n", &spec).unwrap();
    let after_grp = as_grouped(&grp_sheet);
    assert_eq!(after_grp.row_numeric_spacing, Some(vec![Some(1.0), None, Some(2.0)]));
    assert_eq!(
        after_grp.data_sets[0].cells[1..3].iter().map(|r| (r[0].active_number(), r[1].active_number())).collect::<Vec<_>>(),
        vec![(Some(15.0), Some(16.0)), (Some(20.0), Some(21.0))]
    );
}

#[test]
fn r1_s04_07_average_bins_handles_presummarized_intervals_and_text() {
    let ctx = TransformContext::default();
    let tol = (1e-12, 0.0);

    // 1. Pre-summarized MeanSdN pools moments accurately (unbiased between-group variance: SS=16 -> sd=sqrt(16/3)).
    let sd_sheet =
        xy_3sub_clean("sd", SubcolumnMode::MeanSdN, &[1.0, 3.0], &[("A", &[[Some(10.0), Some(0.0), Some(2.0)], [Some(14.0), Some(0.0), Some(2.0)]])]);
    let sd_out = execute_prune(&sd_sheet, PruneMethod::AverageBins(2), &ctx).unwrap();
    let binned_sd = as_xy(&sd_out.data_sheet);
    assert_approx(binned_sd.x_cells[0][0].active_number().unwrap(), 2.0, 1e-12);
    assert_cells_3(&binned_sd.data_sets[0].cells[0], [SubExp::Num(12.0), SubExp::Num((16.0_f64 / 3.0).sqrt()), SubExp::Num(4.0)], tol, "MeanSdN bin");

    // 2. Unpoolable interval mode MeanLowHigh clears interval bounds and warns cleanly.
    let lh_sheet = xy_3sub_clean(
        "lh",
        SubcolumnMode::MeanLowHigh,
        &[1.0, 2.0],
        &[("A", &[[Some(10.0), Some(2.0), Some(3.0)], [Some(20.0), Some(4.0), Some(5.0)]])],
    );
    let lh_out = execute_prune(&lh_sheet, PruneMethod::AverageBins(2), &ctx).unwrap();
    assert!(!lh_out.warnings.is_empty());
    assert_cells_3(&as_xy(&lh_out.data_sheet).data_sets[0].cells[0], [SubExp::Num(15.0), SubExp::Empty, SubExp::Empty], tol, "MeanLowHigh bin");

    // 3. MultipleVariables uniform text preserves label; conflicting text warns cleanly.
    let mv_sheet = mv_sheet_roles(
        "mv",
        &[
            ("Cat", VariableRole::Categorical, &[txt("ctrl"), txt("ctrl"), txt("ctrl"), txt("trt")]),
            ("Val", VariableRole::Continuous, &[num(10.0), num(20.0), num(30.0), txt("oops")]),
        ],
    );
    let mv_out = execute_prune(&mv_sheet, PruneMethod::AverageBins(2), &ctx).unwrap();
    assert!(!mv_out.warnings.is_empty());
    let binned_mv = as_mv(&mv_out.data_sheet);
    assert_eq!(binned_mv.variables[0].cells[0], txt("ctrl"));
    assert!(binned_mv.variables[0].cells[1].is_empty());
    assert_approx(binned_mv.variables[1].cells[0].active_number().unwrap(), 15.0, 1e-12);
    assert_approx(binned_mv.variables[1].cells[1].active_number().unwrap(), 30.0, 1e-12);
}

#[test]
fn r1_s04_09_transpose_xy_preserves_replicates_and_presummarized_with_warning() {
    let ctx = TransformContext::default();
    let mut xy = XyTable::new(SubcolumnMode::RawReplicates(3), 2, 2).unwrap();
    xy.data_sets[0].title = String::from("Wildtype");
    xy.data_sets[1].title = String::from("Mutant");
    for r in 0..2 {
        for s in 0..3 {
            xy.data_sets[0].cells[r][s] = num((r * 10 + s + 1) as f64);
            xy.data_sets[1].cells[r][s] = num((100 + r * 10 + s + 1) as f64);
        }
    }
    let out = execute_transpose(&sheet("xy-rep", TableArchetype::Xy(xy)), true, &ctx).unwrap();
    assert!(!out.warnings.is_empty(), "transposing multi-replicate XY should emit a warning");
    let col = as_col(&out.data_sheet);
    assert_eq!((col.row_count(), col.data_sets.len()), (6, 2));
    let mut flat: Vec<f64> = col.data_sets.iter().flat_map(|ds| ds.cells.iter().filter_map(|r| r[0].active_number())).collect();
    flat.sort_by(f64::total_cmp);
    assert_eq!(flat, vec![1.0, 2.0, 3.0, 11.0, 12.0, 13.0, 101.0, 102.0, 103.0, 111.0, 112.0, 113.0]);

    // Pre-summarized MeanSdN preserves subcolumns into ColumnTable cleanly.
    let msd_sheet = xy_3sub_clean(
        "xy-msd",
        SubcolumnMode::MeanSdN,
        &[1.0, 2.0],
        &[("A", &[[Some(5.0), Some(0.5), Some(4.0)], [Some(9.0), Some(0.8), Some(6.0)]])],
    );
    let msd_out = execute_transpose(&msd_sheet, false, &ctx).unwrap();
    let col_msd = as_col(&msd_out.data_sheet);
    assert_eq!(col_msd.subcolumn_mode, SubcolumnMode::MeanSdN);
    assert_eq!((col_msd.data_sets[1].cells[0][0].active_number(), col_msd.data_sets[1].cells[0][2].active_number()), (Some(9.0), Some(6.0)));
}

#[test]
fn r1_x2_04_import_parse_delimited_text_handles_rfc4180_quotes() {
    let csv = "\"Boston, MA\",\"He said \"\"OK\"\"\",\"9.5\"\r\n\"Austin, TX\",\"3\",10.0\n";
    let mut target = mv_empty("mv-q", 3, 1);
    let spec = clipboard_spec(PlacementMode::Overwrite, CellCoord::new(0, 0, 0), ImportFilterSpec::default());
    let report = import_csv(&mut target, csv, &spec).unwrap();
    assert_eq!((report.cols_placed, report.rows_placed), (3, 2));

    let mv = as_mv(&target);
    assert_eq!((&mv.variables[0].cells[0], &mv.variables[1].cells[0]), (&txt("Boston, MA"), &txt("He said \"OK\"")));
    assert_approx(mv.variables[2].cells[0].active_number().unwrap(), 9.5, 1e-12);
    assert_eq!(mv.variables[0].cells[1], txt("Austin, TX"));
    assert_approx(mv.variables[1].cells[1].active_number().unwrap(), 3.0, 1e-12);
    assert_approx(mv.variables[2].cells[1].active_number().unwrap(), 10.0, 1e-12);
}

#[test]
fn r1_s04_10_curve_calculus_aligns_sparse_and_unsorted_datasets() {
    // Dataset A has points only at x = 0, 2, 4; Dataset B has points at x = 0..=4.
    let sparse = xy_opt(
        "sparse",
        &[0.0, 1.0, 2.0, 3.0, 4.0],
        &[("A", &[Some(0.0), None, Some(4.0), None, Some(8.0)]), ("B", &[Some(10.0), Some(13.0), Some(16.0), Some(19.0), Some(22.0)])],
    );
    let diff_sheet = apply_curve_calculus_to_sheet(&sparse, CurveSheetOp::Differentiate(DerivativeOrder::First)).unwrap();
    let diff_xy = as_xy(&diff_sheet);
    assert_eq!((0..5).map(|r| diff_xy.x_value_at(r)).collect::<Vec<_>>(), vec![Some(0.0), Some(1.0), Some(2.0), Some(3.0), Some(4.0)]);
    assert_eq!(
        (0..5).map(|r| diff_xy.data_sets[0].cells[r][0].active_number()).collect::<Vec<_>>(),
        vec![Some(2.0), None, Some(2.0), None, Some(2.0)]
    );
    assert!((0..5).all(|r| diff_xy.data_sets[1].cells[r][0].active_number() == Some(3.0)));

    // Unsorted X rows with ragged presence + Integrate & Smooth.
    let unsorted = xy_opt(
        "unsorted",
        &[4.0, 1.0, 3.0, 0.0],
        &[("A", &[Some(4.0), None, Some(3.0), Some(0.0)]), ("B", &[Some(8.0), Some(2.0), None, Some(0.0)])],
    );
    let integ_sheet = apply_curve_calculus_to_sheet(&unsorted, CurveSheetOp::Integrate { baseline: 0.0 }).unwrap();
    let integ_xy = as_xy(&integ_sheet);
    assert_eq!((0..4).map(|r| integ_xy.x_value_at(r)).collect::<Vec<_>>(), vec![Some(0.0), Some(1.0), Some(3.0), Some(4.0)]);
    assert_eq!(integ_xy.data_sets[0].cells[1][0].value, CellValue::Empty);
    assert_eq!(integ_xy.data_sets[1].cells[1][0].active_number(), Some(1.0));
    assert_eq!(integ_xy.data_sets[0].cells[2][0].active_number(), Some(4.5));
    assert_eq!(integ_xy.data_sets[1].cells[2][0].value, CellValue::Empty);

    let smooth_sheet = apply_curve_calculus_to_sheet(&unsorted, CurveSheetOp::Smooth(SmoothMethod::MovingAverage { window: 3 })).unwrap();
    let smooth_xy = as_xy(&smooth_sheet);
    assert_eq!(smooth_xy.row_count(), 4);
    assert_eq!(smooth_xy.data_sets[0].cells[1][0].value, CellValue::Empty);
    assert_eq!(smooth_xy.data_sets[1].cells[2][0].value, CellValue::Empty);
    assert!(smooth_xy.data_sets[0].cells[2][0].active_number().is_some());
}

#[test]
fn r1_s04_11_remove_baseline_warns_on_single_and_excluded_cells() {
    let ctx = TransformContext::default();
    let col = col_sheet("col_rb", &[("B", &[num(2.0), empty(), num(0.0), excl(5.0)]), ("T", &[num(10.0), num(20.0), num(30.0), excl(40.0)])]);
    let out = execute_transform(
        &col,
        &TransformAnalysisSpec::RemoveBaseline {
            baseline_columns: vec![0],
            operation: BaselineOperation::Ratio,
            baseline_kind: None,
            retain_unselected_columns: false,
        },
        &ctx,
    )
    .unwrap();
    assert_eq!(out.warnings.len(), 2, "expected warnings on row 2 and row 3 of T only: {:?}", out.warnings);
    assert!(!out.warnings.iter().any(|w| w.contains("row 4")), "excluded row 4 must not warn: {:?}", out.warnings);
    let res = as_col(&out.data_sheet);
    assert_eq!(res.data_sets.len(), 1);
    assert_eq!(res.data_sets[0].cells[0][0].active_number(), Some(5.0));
    assert_eq!(res.data_sets[0].cells[1][0].value, CellValue::Empty);
    assert_eq!(res.data_sets[0].cells[2][0].value, CellValue::Empty);
}

#[test]
fn r1_s04_11_remove_baseline_warns_across_presummarized_subcolumn_modes() {
    struct Case<'a> {
        id: &'a str,
        mode: SubcolumnMode,
        op: BaselineOperation,
        base_rows: &'a [&'a [Cell]],
        trt_rows: &'a [&'a [Cell]],
        min_warnings: usize,
        exact_warnings: bool,
        expected_trt: &'a [[SubExp; 3]],
    }
    let e = empty();
    let cases = [
        Case {
            id: "grp_sd",
            mode: SubcolumnMode::MeanSdN,
            op: BaselineOperation::Difference,
            base_rows: &[&[e.clone(), e.clone(), num(3.0)]],
            trt_rows: &[&[num(15.0), num(2.5), num(3.0)]],
            min_warnings: 1,
            exact_warnings: false,
            expected_trt: &[[SubExp::Empty, SubExp::Empty, SubExp::Num(3.0)]],
        },
        Case {
            id: "grp_cv",
            mode: SubcolumnMode::MeanCvN,
            op: BaselineOperation::Difference,
            base_rows: &[&[e.clone(), e.clone(), num(3.0)], &[num(10.0), num(2.0), num(3.0)]],
            trt_rows: &[&[num(12.0), num(5.0), num(3.0)], &[num(10.0), num(4.0), num(3.0)]],
            min_warnings: 3,
            exact_warnings: false,
            expected_trt: &[[SubExp::Empty, SubExp::Empty, SubExp::Any], [SubExp::Num(0.0), SubExp::Empty, SubExp::Any]],
        },
        Case {
            id: "grp_lh",
            mode: SubcolumnMode::MeanLowHigh,
            op: BaselineOperation::PercentChange,
            base_rows: &[&[e.clone(), e.clone(), e]],
            trt_rows: &[&[num(8.0), num(1.0), num(2.0)]],
            min_warnings: 3,
            exact_warnings: true,
            expected_trt: &[[SubExp::Empty, SubExp::Empty, SubExp::Empty]],
        },
    ];

    let ctx = TransformContext::default();
    for c in cases {
        let s = grouped_sheet(c.id, c.mode, &[], &[("Base", c.base_rows), ("Trt", c.trt_rows)]);
        let out = execute_transform(
            &s,
            &TransformAnalysisSpec::RemoveBaseline {
                baseline_columns: vec![0],
                operation: c.op,
                baseline_kind: None,
                retain_unselected_columns: false,
            },
            &ctx,
        )
        .unwrap();
        if c.exact_warnings {
            assert_eq!(out.warnings.len(), c.min_warnings, "{}: {:?}", c.id, out.warnings);
        } else {
            assert!(out.warnings.len() >= c.min_warnings, "{}: {:?}", c.id, out.warnings);
        }
        let res = as_grouped(&out.data_sheet);
        assert_eq!(res.data_sets.len(), 1);
        for (r, &exp) in c.expected_trt.iter().enumerate() {
            assert_cells_3(&res.data_sets[0].cells[r], exp, (1e-12, 0.0), &format!("{} r{r}", c.id));
        }
    }
}

#[test]
fn r1_s04_12_simulate_seed_preserves_full_u64_precision() {
    let src = sheet("sim-src", TableArchetype::Xy(XyTable::new(SubcolumnMode::Single, 1, 1).unwrap()));
    let ctx = TransformContext::default();

    for seed in [0_u64, 9_007_199_254_740_993_u64, u64::MAX] {
        let spec = TransformAnalysisSpec::Simulate {
            seed,
            row_count: 3,
            replicates: 1,
            x_min: 0.0,
            x_max: 2.0,
            equation_id: String::from("linear"),
            parameters: vec![(String::from("slope"), 1.0), (String::from("intercept"), 0.0)],
            noise: SimulationNoise::Gaussian { sd: 0.5 },
            simulation_mode: None,
        };
        let out = execute_transform(&src, &spec, &ctx).unwrap();
        assert_seed_summary_cell(&out.summary_tab.rows, &out.summary_tab.row_labels, seed);
        assert!(format!("{:?}", out.summary_tab).contains(&seed.to_string()));

        let analysis = AnalysisSpec::new("an-sim", "sim-src", AnalysisKind::Transform(spec)).unwrap();
        let res = execute_analysis_transform(&src, &analysis, &ctx).unwrap();
        assert_seed_summary_cell(&res.tabs[0].rows, &res.tabs[0].row_labels, seed);
    }
}

#[test]
fn r1_s04_12_random_sample_seed_preserves_full_u64_precision_and_reproduces() {
    let cells: Vec<_> = (0..20).map(|r| num(r as f64)).collect();
    let src = mv_sheet("mv-src", &[("A", &cells)]);
    let ctx = TransformContext::default();

    for seed in [9_007_199_254_740_993_u64, u64::MAX] {
        let spec = TransformAnalysisSpec::RandomSample { seed, sample_size: 5, stratify_column: None, proportional_allocation: false };
        let out = execute_transform(&src, &spec, &ctx).unwrap();
        assert_seed_summary_cell(&out.summary_tab.rows, &out.summary_tab.row_labels, seed);

        let seed_idx = out.summary_tab.row_labels.iter().position(|label| label == "Seed").unwrap();
        let ResultCell::Text(displayed_seed) = &out.summary_tab.rows[seed_idx][0] else {
            panic!("expected ResultCell::Text for Seed row, got {:?}", out.summary_tab.rows[seed_idx][0]);
        };
        let parsed_seed = displayed_seed.parse::<u64>().unwrap();
        assert_eq!(parsed_seed, seed);

        let rerun = execute_transform(
            &src,
            &TransformAnalysisSpec::RandomSample { seed: parsed_seed, sample_size: 5, stratify_column: None, proportional_allocation: false },
            &ctx,
        )
        .unwrap();
        assert_eq!(rerun.data_sheet.archetype, out.data_sheet.archetype);
    }
}

#[test]
fn r2_s04_01_binomial_trials_bound_and_btrs_precision() {
    let max_exact: u64 = 1_u64 << 53;
    for bad_trials in [max_exact + 1, 10_000_000_000_000_000_000_u64, u64::MAX] {
        let cfg = DistributionSimulationConfig {
            sheet_id: String::from("sim_bad"),
            title: String::from("Bad Binomial"),
            n_rows: 16,
            seed: 7,
            columns: vec![SimulatedColumnSpec {
                name: String::from("B"),
                distribution: SimulatedDistribution::Binomial { trials: bad_trials, p: 0.5 },
            }],
            use_multiple_variables: false,
        };
        assert!(matches!(simulate_distribution_columns(&cfg), Err(TransformError::InvalidSpec { .. })), "trials={bad_trials}");
    }

    let cases = [(max_exact, 0.5_f64), (1_000_000_000_000_000_u64, 0.27_f64), (2_000_000_000_000_u64, 1e-11_f64)];
    let n_rows = 4_000_usize;
    let cfg = DistributionSimulationConfig {
        sheet_id: String::from("sim_ok"),
        title: String::from("Large Binomial"),
        n_rows,
        seed: 2026,
        columns: cases
            .iter()
            .enumerate()
            .map(|(i, &(trials, p))| SimulatedColumnSpec { name: format!("B{i}"), distribution: SimulatedDistribution::Binomial { trials, p } })
            .collect(),
        use_multiple_variables: false,
    };

    let col_table = as_col(&simulate_distribution_columns(&cfg).unwrap()).clone();
    for (col_idx, &(trials, p)) in cases.iter().enumerate() {
        let vals = col_table.active_column_values(col_idx);
        assert_eq!(vals.len(), n_rows);
        assert!(vals.iter().all(|&v| v.is_finite() && v >= 0.0 && v <= trials as f64 && v.fract() == 0.0), "invalid draw for trials={trials}");
        let expected_mean = (trials as f64) * p;
        let expected_sd = ((trials as f64) * p * (1.0 - p)).sqrt();
        let se_mean = expected_sd / (n_rows as f64).sqrt();
        let (emp_mean, emp_sd) = mean_and_sd(&vals);
        assert!((emp_mean - expected_mean).abs() <= 5.0 * se_mean, "col {col_idx}: mean {emp_mean} vs {expected_mean} (SE={se_mean})");
        let sd_ratio = emp_sd / expected_sd;
        assert!((0.90..=1.10).contains(&sd_ratio), "col {col_idx}: SD ratio {sd_ratio} out of [0.90, 1.10]");
    }
}

#[test]
fn r2_s04_07_simulation_and_tidy_cell_budgets() {
    let sim_cfg = DistributionSimulationConfig {
        sheet_id: String::from("sim_oom"),
        title: String::from("Over Budget"),
        n_rows: 1_000_000,
        seed: 1,
        columns: (0..11)
            .map(|i| SimulatedColumnSpec { name: format!("C{i}"), distribution: SimulatedDistribution::Uniform { min: 0.0, max: 1.0 } })
            .collect(),
        use_multiple_variables: false,
    };
    assert!(MAX_IMPORT_CELLS < sim_cfg.n_rows * sim_cfg.columns.len());
    assert!(simulate_distribution_columns(&sim_cfg).is_err());

    let (tall_rows, extra_groups) = (10_000_usize, 1_005_usize);
    let mut tidy_rows: Vec<Vec<String>> = (0..tall_rows).map(|_| str_vec(&["G0", "1.0"])).collect();
    tidy_rows.extend((0..extra_groups).map(|g| vec![format!("G{}", g + 1), String::from("1.0")]));
    let tidy_map = TidyColumnMapping { x_col: None, group_col: 0, replicate_col: None, value_col: 1, excluded_col: None };
    assert!(
        pivot_tidy_long_to_datasheet("Tidy Budget", &str_vec(&["Group", "Value"]), &tidy_rows, &tidy_map, TargetArchetypeKind::Column, '.').is_err()
    );
}

#[test]
fn r2_s04_09_stratified_sampling_ignores_excluded_and_missing_strata() {
    let s = mv_sheet(
        "mv_strat",
        &[
            (
                "Stratum",
                &[
                    txt("Ctrl"),
                    txt("Ctrl"),
                    txt("Ctrl"),
                    txt("Drug"),
                    txt("Drug"),
                    txt("Drug"),
                    excl_txt("Ctrl"),
                    excl_txt("Drug"),
                    empty(),
                    txt("   "),
                ],
            ),
            ("Measurement", &[num(1.0), num(2.0), num(3.0), num(4.0), num(5.0), num(6.0), num(900.0), num(901.0), num(902.0), num(903.0)]),
        ],
    );

    for proportional in [true, false] {
        let cfg = RowSampleConfig {
            seed: 99,
            sample_size: 4,
            stratify_column: Some(0),
            proportional_allocation: proportional,
            output_id: Some(String::from("samp_ok")),
            output_title: Some(String::from("Sampled")),
        };
        let indices = sample_row_indices(&s, &cfg).unwrap();
        assert_eq!(indices.len(), 4);
        assert!(indices.iter().all(|&idx| idx < 6), "sampled excluded/blank indices: {indices:?}");

        let out_mv = as_mv(&random_sample_rows(&s, &cfg).unwrap()).clone();
        assert_eq!(out_mv.row_count(), 4);
        assert!(out_mv.variables[1].cells.iter().all(|c| c.active_number().unwrap() < 100.0));
    }

    let over_cfg =
        RowSampleConfig { seed: 99, sample_size: 7, stratify_column: Some(0), proportional_allocation: true, output_id: None, output_title: None };
    assert!(matches!(sample_row_indices(&s, &over_cfg), Err(TransformError::InvalidSpec { .. })));
    assert!(matches!(random_sample_rows(&s, &over_cfg), Err(TransformError::InvalidSpec { .. })));

    let empty_s = mv_sheet("mv_empty_s", &[("A", &[excl_txt("Ctrl"), empty()])]);
    let cfg_one =
        RowSampleConfig { seed: 1, sample_size: 1, stratify_column: Some(0), proportional_allocation: true, output_id: None, output_title: None };
    assert!(matches!(random_sample_rows(&empty_s, &cfg_one), Err(TransformError::InvalidSpec { .. })));
}

#[test]
fn r2_s04_10_randomize_subjects_rejects_duplicate_ids_and_labels() {
    for (id, subjects, groups) in [
        ("rand_dup_subj", &["S1", "S2", " S1 "][..], &["Ctrl", "Drug"][..]),
        ("rand_dup_grp", &["S1", "S2", "S3", "S4"][..], &["Ctrl", " Ctrl "][..]),
    ] {
        let cfg = SubjectRandomizationConfig {
            sheet_id: id.to_owned(),
            title: id.to_owned(),
            subject_ids: str_vec(subjects),
            groups: groups.iter().map(|&g| GroupAllocationWeight::new(g)).collect(),
            scheme: AllocationScheme::CompleteBalanced,
            seed: 1,
        };
        assert!(matches!(randomize_subjects_to_groups(&cfg), Err(TransformError::InvalidSpec { .. })), "{id}");
    }

    let valid = SubjectRandomizationConfig {
        sheet_id: String::from("rand_trim"),
        title: String::from("Trimmed Valid"),
        subject_ids: str_vec(&[" S1 ", "S2 ", " S3", "S4"]),
        groups: vec![GroupAllocationWeight::new(" Ctrl "), GroupAllocationWeight::new("Drug ")],
        scheme: AllocationScheme::CompleteBalanced,
        seed: 42,
    };
    let out = randomize_subjects_to_groups(&valid).unwrap();
    let mv = as_mv(&out.data_sheet);
    let mut ids: Vec<&str> = mv.variables[0].cells.iter().filter_map(Cell::active_text).collect();
    ids.sort_unstable();
    assert_eq!(ids, vec!["S1", "S2", "S3", "S4"]);
    assert!(mv.variables[4].cells.iter().filter_map(Cell::active_text).all(|g| g == "Ctrl" || g == "Drug"));
}

#[test]
fn r2_s04_12_execute_select_clears_calculated_role_on_snapshot() {
    let mut mv =
        mv_table(&[("Raw", &[num(1.0), num(2.0), num(3.0)]), ("Doubled", &[empty(), empty(), empty()]), ("Tag", &[empty(), empty(), empty()])]);
    mv.variables[1].set_calculated_formula("=Raw * 2");
    mv.variables[2].set_calculated_formula("=if(Raw > 1.5, \"High\", \"Low\")");
    evaluate_calculated_variables(&mut mv, None).unwrap();
    let s = sheet("mv_calc", TableArchetype::MultipleVariables(mv));

    let subset_ctx = TransformContext { selected_data_sets: vec![1, 2], ..TransformContext::default() };
    let sub_mv = as_mv(&execute_select(&s, &[], TableKind::MultipleVariables, &subset_ctx).unwrap().data_sheet).clone();
    sub_mv.validate().unwrap();
    assert_eq!(
        (&sub_mv.variables[0].source, sub_mv.variables[0].role, sub_mv.variables[0].role_inferred),
        (&VariableSource::Entered, VariableRole::Continuous, true)
    );
    assert_eq!(
        (&sub_mv.variables[1].source, sub_mv.variables[1].role, sub_mv.variables[1].role_inferred),
        (&VariableSource::Entered, VariableRole::Categorical, true)
    );
    assert_eq!(
        (sub_mv.variables[0].cells[2].active_number(), sub_mv.variables[1].cells[0].active_text(), sub_mv.variables[1].cells[1].active_text()),
        (Some(6.0), Some("Low"), Some("High"))
    );

    let full_mv =
        as_mv(&execute_select(&s, &[SelectRule::RowRange(0, 1)], TableKind::MultipleVariables, &TransformContext::default()).unwrap().data_sheet)
            .clone();
    assert!(matches!(full_mv.variables[1].source, VariableSource::Calculated { .. }) && full_mv.variables[1].role == VariableRole::Calculated);
}

#[test]
fn fa_sec03_01_select_column_to_xy_and_survival_shifts_notes_and_warns() {
    let mut s = col_sheet("col-sel", &[("TimeX", &[excl(1.0), num(2.0)]), ("SignalY", &[num(10.0), excl(20.0)])]);
    add_excl(&mut s, CellCoord::new(0, 0, 0), "qc0", "bad axis point");
    add_excl(&mut s, CellCoord::new(1, 1, 0), "qc1", "bad response");

    let ctx = TransformContext::default();
    for target in [TableKind::Xy, TableKind::Survival] {
        let out = execute_select(&s, &[], target, &ctx).unwrap();
        assert_eq!(out.data_sheet.exclusion_notes.len(), 1, "col-0 axis note must not misalign for {target:?}");
        assert_eq!(
            (out.data_sheet.exclusion_notes[0].coord, out.data_sheet.exclusion_notes[0].reason_tag.as_str()),
            (CellCoord::new(1, 0, 0), "qc1")
        );
        assert!(out.warnings.iter().any(|w| w.contains("could not be retained as cell exclusion notes")), "{target:?}: {:?}", out.warnings);
    }
}

#[test]
fn fa_sec03_02_transpose_guards_notes_dates_and_warnings() {
    let ctx = TransformContext::default();

    // 1. 0-row table rejected cleanly.
    assert!(matches!(execute_transpose(&col_empty("empty-col", 2, 0), true, &ctx), Err(TransformError::InvalidInput { .. })));

    // 2. Column transpose swaps exclusion note (row, ds) -> (ds, row).
    let mut col_s = col_empty("tr-notes", 3, 2);
    as_col_mut(&mut col_s).data_sets[2].cells[1][0] = excl(99.0);
    add_excl(&mut col_s, CellCoord::new(1, 2, 0), "qc", "col2 row1");
    let tr_col = execute_transpose(&col_s, true, &ctx).unwrap();
    assert_eq!(tr_col.data_sheet.exclusion_notes.len(), 1);
    assert_eq!(tr_col.data_sheet.exclusion_notes[0].coord, CellCoord::new(2, 1, 0));

    // 3. Xy DateOrElapsedTime preserves text labels & emits X-discard warning when !swap_titles.
    let mut xy_dt =
        XyTable::new_with_x_mode(XColumnMode::DateOrElapsedTime { unit_label: String::from("day") }, SubcolumnMode::Single, 1, 2).unwrap();
    xy_dt.x_cells = vec![vec![txt("2026-01-01")], vec![txt("2026-01-02")]].into();
    xy_dt.data_sets[0].cells = vec![vec![num(5.0)], vec![num(6.0)]].into();
    let dt_sheet = sheet("xy-dt", TableArchetype::Xy(xy_dt));

    let tr_swap = execute_transpose(&dt_sheet, true, &ctx).unwrap();
    let c_swap = as_col(&tr_swap.data_sheet);
    assert_eq!(
        (c_swap.data_sets[0].title.as_str(), c_swap.data_sets[1].title.as_str(), c_swap.row_titles.as_slice()),
        ("2026-01-01", "2026-01-02", [String::from("A")].as_slice())
    );
    let tr_noswap = execute_transpose(&dt_sheet, false, &ctx).unwrap();
    assert!(tr_noswap.warnings.iter().any(|w| w.contains("discarded source X values")), "{:?}", tr_noswap.warnings);

    // 4. X error subcolumns + -0.0 X coordinate normalize "-0" -> "0" and warn of omitted X error subcolumns.
    let mut xy_err = XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::MeanSdN }, SubcolumnMode::Single, 1, 1).unwrap();
    xy_err.x_cells[0] = vec![num(-0.0), num(0.5), num(3.0)];
    xy_err.data_sets[0].cells[0][0] = num(12.0);
    let tr_err = execute_transpose(&sheet("xy-xerr", TableArchetype::Xy(xy_err)), true, &ctx).unwrap();
    assert_eq!(as_col(&tr_err.data_sheet).data_sets[0].title, "0");
    assert!(tr_err.warnings.iter().any(|w| w.contains("X error subcolumns")), "{:?}", tr_err.warnings);
}

#[test]
fn fa_sec03_03_multi_info_sheet_dirty_scalar_and_import_filter_info() {
    let mut info_a = info_with_numbers("info-a", &[("K", 10.0)]);
    let info_b = info_with_numbers("info-b", &[("K", 50.0)]);
    let sheets = [info_a.clone(), info_b];
    let ctx = TransformContext { info_sheet: Some(&info_a), info_sheets: &sheets, ..TransformContext::default() };
    let s = xy_single("s-info", &[1.0, 2.0], &[&[25.0, 50.0]]);

    // Explicit hook targets info-b (K=50) while info_sheet is info-a (K=10).
    let hook_b = NormalizeAnchor::Hooked(HookSource::InfoConstant { info_sheet_id: Some(SheetId::new("info-b")), constant_name: String::from("K") });
    let norm_b = execute_normalize(&s, &NormalizeAnchor::FixedValue(0.0), &hook_b, true, true, &ctx).unwrap();
    let n_xy = as_xy(&norm_b.data_sheet);
    assert_approx(n_xy.data_sets[0].cells[0][0].active_number().unwrap(), 50.0, 1e-12);
    assert_approx(n_xy.data_sets[0].cells[1][0].active_number().unwrap(), 100.0, 1e-12);

    // Unknown explicit info_sheet_id rejects cleanly instead of silently reading info_a.
    let hook_missing =
        NormalizeAnchor::Hooked(HookSource::InfoConstant { info_sheet_id: Some(SheetId::new("missing-info")), constant_name: String::from("K") });
    assert!(matches!(
        execute_normalize(&s, &NormalizeAnchor::FixedValue(0.0), &hook_missing, true, true, &ctx),
        Err(TransformError::MissingHook { .. })
    ));

    // Dirty upstream ResultSheet scalar hook rejects cleanly.
    let spec =
        AnalysisSpec::new("up", "s-info", AnalysisKind::Transform(TransformAnalysisSpec::Transpose { swap_row_and_column_titles: false })).unwrap();
    let mut dirty_res = ResultSheet::new(spec).unwrap();
    dirty_res.status = ResultStatus::Dirty;
    dirty_res.scalars.push(ResultScalarEntry { key: String::from("Ref"), value: 100.0, units: None, data_set_index: None });
    let dirty_ctx = TransformContext { result_sheets: std::slice::from_ref(&dirty_res), ..TransformContext::default() };
    let hook_dirty = NormalizeAnchor::Hooked(HookSource::ResultScalar {
        result_sheet_id: SheetId::new("up"),
        parameter_key: String::from("Ref"),
        data_set_index: None,
    });
    let dirty_err = execute_normalize(&s, &NormalizeAnchor::FixedValue(0.0), &hook_dirty, true, true, &dirty_ctx).unwrap_err();
    assert!(matches!(dirty_err, TransformError::MissingHook { .. }) && dirty_err.to_string().contains("dirty"), "{dirty_err:?}");

    // Import pipeline forwards InfoSheet into filter exclude_row_predicate.
    let mut dst = col_empty("imp-f", 1, 1);
    let link = clipboard_spec(
        PlacementMode::Overwrite,
        CellCoord::new(0, 0, 0),
        ImportFilterSpec { exclude_row_predicate: Some(String::from("col(0) > Info(\"K\")")), ..ImportFilterSpec::default() },
    );
    apply_import_link_pipeline(
        &mut dst,
        &link,
        ImportSourcePayload::DelimitedText { text: "5\n15\n", delimiter: ',', decimal_separator: '.' },
        &Default::default(),
        Some(&mut info_a),
    )
    .unwrap();
    let dst_col = as_col(&dst);
    assert_eq!(dst_col.data_sets[0].cells[0][0].active_number(), Some(5.0));
    assert!(dst_col.data_sets[0].cells[1][0].excluded);
}

#[test]
fn fa_sec03_04_contingency_validation_after_math_norm_and_prune() {
    let s = contingency_sheet("cont", &[&[3.0, 2.0], &[4.0, 5.0]]);
    let ctx = TransformContext::default();
    for (label, res) in [
        ("negative math", execute_math_op(&s, &MathTransformOp::AddConstant(-10.0), ErrorPropagationMode::FirstOrderDeltaMethod, &ctx)),
        ("fractional norm", execute_normalize(&s, &NormalizeAnchor::FixedValue(0.0), &NormalizeAnchor::FixedValue(10.0), false, false, &ctx)),
    ] {
        assert!(matches!(res, Err(TransformError::Doc(DocError::InvalidCellValue { archetype: TableKind::Contingency, .. }))), "{label}: {res:?}");
    }
    let prune = execute_prune(&s, PruneMethod::AverageBins(2), &ctx);
    assert!(matches!(prune, Err(TransformError::IncompatibleTable { kind: TableKind::Contingency, .. })));
}

#[test]
fn fa_sec03_05_prune_log_spaced_sorts_unsorted_and_descending_x() {
    let ctx = TransformContext::default();
    for xs in [[1000.0, 100.0, 10.0, 1.0], [100.0, 1.0, 1000.0, 10.0]] {
        let ys: Vec<f64> = xs.iter().map(|&x| x * 2.0).collect();
        let out_xy =
            as_xy(&execute_prune(&xy_single("log-xy", &xs, &[&ys]), PruneMethod::LogarithmicSpacing { target_points: 2 }, &ctx).unwrap().data_sheet)
                .clone();
        let retained: Vec<f64> = (0..out_xy.row_count()).map(|r| out_xy.x_value_at(r).unwrap()).collect();
        assert_eq!(retained.len(), 2, "must pick endpoints: {retained:?}");
        assert!(retained.contains(&1.0) && retained.contains(&1000.0), "got {retained:?}");
    }
}

#[test]
fn fa_sec03_06_curve_auc_options_and_tied_lowess_weights() {
    let pts = [(0.0, 0.0), (1.0, 2.0), (2.0, 0.0)];
    for bad in [
        AucOptions { min_peak_height: -0.1, ..AucOptions::default() },
        AucOptions { min_peak_height: f64::NAN, ..AucOptions::default() },
        AucOptions { min_area_fraction: -0.05, ..AucOptions::default() },
        AucOptions { min_area_fraction: 1.5, ..AucOptions::default() },
        AucOptions { min_area_fraction: f64::INFINITY, ..AucOptions::default() },
    ] {
        assert!(matches!(compute_auc(&pts, &bad), Err(TransformError::InvalidSpec { .. })));
    }

    // All tied X values (max_d == 0): robustness iterations must downweight the outlier at y=100.0.
    let smoothed =
        smooth_xy(&[(5.0, 10.0), (5.0, 11.0), (5.0, 10.5), (5.0, 100.0)], SmoothMethod::Lowess { span: 1.0, robustness_iters: 3 }).unwrap();
    let unweighted_mean = (10.0 + 11.0 + 10.5 + 100.0) / 4.0;
    assert!(smoothed[0].1 < 15.0 && smoothed[0].1 < unweighted_mean - 15.0, "tied LOWESS ignored robustness weights: {smoothed:?}");
}

#[test]
fn fa_sec03_07_normalize_wide_span_simulate_wide_bounds_and_cv_warnings() {
    let ctx = TransformContext::default();

    // 1. Wide normalization span (-1e308 to +1e308) uses half-scaling without overflowing span.
    let norm_wide = execute_normalize(
        &xy_single("wide-n", &[1.0], &[&[0.0]]),
        &NormalizeAnchor::FixedValue(-1e308),
        &NormalizeAnchor::FixedValue(1e308),
        true,
        true,
        &ctx,
    )
    .unwrap();
    assert_approx(as_xy(&norm_wide.data_sheet).data_sets[0].cells[0][0].active_number().unwrap(), 50.0, 1e-12);

    // 2. MeanCvN zero normalized center blanks CV and appends warning.
    let cv_sheet = xy_3sub_clean("cv-n", SubcolumnMode::MeanCvN, &[1.0], &[("A", &[[Some(10.0), Some(15.0), Some(4.0)]])]);
    let cv_norm = execute_normalize(&cv_sheet, &NormalizeAnchor::FixedValue(10.0), &NormalizeAnchor::FixedValue(20.0), true, true, &ctx).unwrap();
    assert!(as_xy(&cv_norm.data_sheet).data_sets[0].cells[0][1].is_empty());
    assert!(cv_norm.warnings.iter().any(|w| w.contains("CV%") && w.contains("blanked")), "{:?}", cv_norm.warnings);

    // 3. Simulate wide x_min = -1e308, x_max = +1e308 avoids overflow in x_max - x_min.
    let sim = simulate_xy_sheet(
        "sim-w",
        "Wide Sim",
        1,
        &XySimulationSpec {
            row_count: 3,
            replicates: 1,
            x_min: -1e308,
            x_max: 1e308,
            equation_id: "linear",
            parameters: &[(String::from("slope"), 0.0), (String::from("intercept"), 1.0)],
            noise: SimulationNoise::None,
        },
    )
    .unwrap();
    let sim_xy = as_xy(&sim);
    assert_eq!((sim_xy.x_value_at(0), sim_xy.x_value_at(2)), (Some(-1e308), Some(1e308)));
    assert_approx(sim_xy.x_value_at(1).unwrap(), 0.0, 1e-12);
}

#[test]
fn fa_sec03_11_import_unstack_width_subcol_anchor_and_internal_budget() {
    let mut dst_col = col_empty("dst-un", 1, 1);

    // 1. unstack_by_group rejects 3-column payload instead of dropping col 2.
    let spec_unstack = clipboard_spec(
        PlacementMode::Overwrite,
        CellCoord::new(0, 0, 0),
        ImportFilterSpec { unstack_group_column: Some(0), ..ImportFilterSpec::default() },
    );
    assert!(matches!(import_csv(&mut dst_col, "A,1,99\nB,2,88\n", &spec_unstack), Err(TransformError::InvalidSpec { .. })));

    // 2. anchor.subcol >= subs_per_col rejects cleanly.
    let spec_bad_sub = clipboard_spec(PlacementMode::Overwrite, CellCoord::new(0, 0, 1), ImportFilterSpec::default());
    assert!(matches!(import_csv(&mut dst_col, "10\n20\n", &spec_bad_sub), Err(TransformError::InvalidSpec { .. })));

    // 3. InternalData extract enforces MAX_IMPORT_CELLS budget before cloning.
    let huge_src = col_empty("huge-src", 1_000, 11_000);
    let internal_spec = ImportLinkSpec {
        source: LinkSource::InternalSheet {
            sheet_id: SheetId::new("huge-src"),
            kind: InternalLinkKind::DataSheet,
            tab_id: None,
            range: SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(10_999, 999, 0)),
        },
        filter: ImportFilterSpec::default(),
        placement: ImportPlacementSpec::default(),
    };
    let err_budget =
        apply_import_link_pipeline(&mut dst_col, &internal_spec, ImportSourcePayload::InternalData(&huge_src), &Default::default(), None)
            .unwrap_err();
    assert!(matches!(err_budget, TransformError::InvalidSpec { .. }));
}

#[test]
fn fa_sec03_12_math_antilog_rejects_degenerate_base_one_and_non_positive() {
    let s = xy_single("xy-anti", &[1.0, 2.0], &[&[3.0, 4.0]]);
    let ctx = TransformContext::default();
    for bad_base in [1.0, 0.0, -2.0, f64::NAN] {
        let op = MathTransformOp::Antilog { base: bad_base };
        assert!(
            matches!(
                execute_math_transform(&s, None, Some(&op), ErrorPropagationMode::FirstOrderDeltaMethod, &ctx),
                Err(TransformError::InvalidSpec { .. })
            ),
            "base={bad_base}"
        );
    }
    let ok = execute_math_op(&s, &MathTransformOp::Antilog { base: 2.0 }, ErrorPropagationMode::FirstOrderDeltaMethod, &ctx).unwrap();
    assert_approx(as_xy(&ok.data_sheet).data_sets[0].cells[0][0].active_number().unwrap(), 8.0, 1e-12);
}

#[test]
fn fa_sec03_14_randomize_huge_seed_omits_lossy_scalar() {
    let s = col_nums("rs-src", &[("A", &[0.0, 1.0, 2.0, 3.0, 4.0])]);
    let ctx = TransformContext::default();
    for (id, seed, expected_scalar) in [("rs-huge", (1_u64 << 53) + 1, None), ("rs-small", 1234_u64, Some(1234.0))] {
        let spec = AnalysisSpec::new(
            id,
            "rs-src",
            AnalysisKind::Transform(TransformAnalysisSpec::RandomSample {
                seed,
                sample_size: 3,
                stratify_column: None,
                proportional_allocation: true,
            }),
        )
        .unwrap();
        let res = execute_analysis_transform(&s, &spec, &ctx).unwrap();
        assert_eq!(res.lookup_scalar("seed", None), expected_scalar, "seed={seed}");
    }
}

#[test]
fn fa_sec03_15_exponential_overflow_and_ci_import_text() {
    let cfg = DistributionSimulationConfig {
        sheet_id: String::from("exp-inf"),
        title: String::from("Exp Inf"),
        n_rows: 16,
        seed: 42,
        columns: vec![SimulatedColumnSpec { name: String::from("E"), distribution: SimulatedDistribution::Exponential { rate: 1e-320 } }],
        use_multiple_variables: false,
    };
    assert!(matches!(simulate_distribution_columns(&cfg), Err(TransformError::EvalError { .. })));

    let res_sheet = result_sheet_with_tab(
        "res-ci",
        ResultTab {
            id: String::from("summary"),
            title: String::from("Summary"),
            kind: ResultTabKind::MainSummary,
            column_headers: str_vec(&["95% CI"]),
            row_labels: str_vec(&["Param", "Wide"]),
            rows: vec![
                vec![ResultCell::ConfidenceInterval { lower: CiBound::Finite(1.5), upper: CiBound::Finite(4.25) }],
                vec![ResultCell::ConfidenceInterval { lower: CiBound::Open, upper: CiBound::Finite(2.0) }],
            ],
            footnotes: Vec::new(),
        },
    );
    let mut dst = mv_empty("ci-dst", 1, 2);
    let link_spec = ImportLinkSpec {
        source: LinkSource::InternalSheet {
            sheet_id: SheetId::new("res-ci"),
            kind: InternalLinkKind::TerminalResultSheet,
            tab_id: Some(String::from("summary")),
            range: SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(1, 0, 0)),
        },
        filter: ImportFilterSpec::default(),
        placement: ImportPlacementSpec::default(),
    };
    apply_import_link_pipeline(&mut dst, &link_spec, ImportSourcePayload::InternalResult(&res_sheet), &Default::default(), None).unwrap();
    let dst_mv = as_mv(&dst);
    assert_eq!((dst_mv.variables[0].cells[0].active_text(), dst_mv.variables[0].cells[1].active_text()), (Some("[1.5, 4.25]"), Some("[-inf, 2]")));
}

#[test]
fn audit_54_negative_slope_swaps_bounds_exclusions_notes_and_partial_limits() {
    let ctx = TransformContext::default();

    // 1. Negative derivative LinearScale(-2, 10) on MeanLowHigh swaps values, `.excluded`, and `CellExclusionNote` subcol 1 <-> 2.
    let mut mlh = xy_3sub_clean("neg-mlh", SubcolumnMode::MeanLowHigh, &[1.0], &[("A", &[[Some(5.0), Some(1.5), Some(3.0)]])]);
    add_excl(&mut mlh, CellCoord::new(0, 0, 1), "qc", "lower asymmetric tail excluded");
    let op = MathTransformOp::Preset(MathTransformPreset::LinearScale { slope: -2.0, intercept: 10.0 });
    let out = execute_math_op(&mlh, &op, ErrorPropagationMode::FirstOrderDeltaMethod, &ctx).unwrap();
    let row = &as_xy(&out.data_sheet).data_sets[0].cells[0];
    assert_approx_eq(row[0].active_number().unwrap(), 0.0, 1e-12, 0.0, "center");
    assert!(!row[1].excluded);
    assert_approx_eq(row[1].active_number().unwrap(), 6.0, 1e-12, 0.0, "swapped -Err");
    assert!(row[2].excluded && row[2].value.finite_f64() == Some(3.0));
    assert_eq!(out.data_sheet.exclusion_notes.len(), 1);
    assert_eq!(out.data_sheet.exclusion_notes[0].coord, CellCoord::new(0, 0, 2));

    // 2. Partial-missing + asymmetric exclusion in UpperLowerLimits under negative baseline Ratio & empty-center Reciprocal.
    let mut lim =
        xy_3sub_clean("neg-ul", SubcolumnMode::UpperLowerLimits, &[1.0, 2.0], &[("A", &[[Some(10.0), Some(8.0), None], [None, Some(2.0), None]])]);
    add_excl(&mut lim, CellCoord::new(0, 0, 1), "qc", "partial lower excluded");

    let base_out = execute_remove_baseline_kind(&lim, &BaselineKind::Constant(-2.0), BaselineOperation::Ratio, &ctx).unwrap();
    let base_xy = as_xy(&base_out.data_sheet);
    assert_approx_eq(base_xy.data_sets[0].cells[0][0].active_number().unwrap(), -5.0, 1e-12, 0.0, "center");
    assert!(base_xy.data_sets[0].cells[0][1].is_empty() && !base_xy.data_sets[0].cells[0][1].excluded);
    assert!(base_xy.data_sets[0].cells[0][2].excluded && base_xy.data_sets[0].cells[0][2].value.finite_f64() == Some(-4.0));
    assert_eq!(base_out.data_sheet.exclusion_notes.len(), 1);
    assert_eq!(base_out.data_sheet.exclusion_notes[0].coord, CellCoord::new(0, 0, 2));
    assert!(base_xy.data_sets[0].cells[1][1].is_empty());
    assert_approx_eq(base_xy.data_sets[0].cells[1][2].active_number().unwrap(), -1.0, 1e-12, 0.0, "partial swapped");

    let recip_out = execute_math_op(&lim, &MathTransformOp::Reciprocal, ErrorPropagationMode::ReplicateEndpoints, &ctx).unwrap();
    let rec_row1 = &as_xy(&recip_out.data_sheet).data_sets[0].cells[1];
    assert!(rec_row1[1].is_empty());
    assert_approx_eq(rec_row1[2].active_number().unwrap(), 0.5, 1e-12, 0.0, "empty-center partial reciprocal");
}

#[test]
fn audit_55_domain_blanked_spread_emits_explicit_warnings() {
    // MeanCvN with mean_out == 0 emits explicit spread-blanked warning.
    // (UpperLowerLimits Ln OOD lower bound warning is covered in `d1_normalization::math_transform_decreasing_monotone_endpoints_preserve_lower_upper_ordering`.)
    let cv_sheet = xy_3sub_clean("cv-zero", SubcolumnMode::MeanCvN, &[1.0], &[("A", &[[Some(1.0), Some(10.0), Some(5.0)]])]);
    let cv_out = execute_math_op(&cv_sheet, &MathTransformOp::Ln, ErrorPropagationMode::FirstOrderDeltaMethod, &TransformContext::default()).unwrap();
    assert_eq!(cv_out.warnings.len(), 1);
    assert!(cv_out.warnings[0].contains("CV% spread blanked"));
}

#[test]
fn audit_60_select_and_transform_carries_xy_x_and_survival_times() {
    let mut xy_sheet = xy_single("xy-proj", &[1.0, 2.0, 3.0], &[&[10.0, 20.0, 30.0], &[20.0, 40.0, 60.0]]);
    if let TableArchetype::Xy(xy) = &mut xy_sheet.archetype {
        xy.x_title = String::from("Concentration");
        xy.data_sets[0].title = String::from("Y0");
        xy.data_sets[1].title = String::from("Y1");
    }
    add_excl(&mut xy_sheet, CellCoord::new(1, 1, 0), "qc", "outlier");

    let ctx_one = TransformContext { selected_data_sets: vec![1], ..TransformContext::default() };
    let col_out = execute_select(&xy_sheet, &[], TableKind::Column, &ctx_one).unwrap();
    let col_tbl = as_col(&col_out.data_sheet);
    assert_eq!(col_tbl.data_sets.iter().map(|d| d.title.as_str()).collect::<Vec<_>>(), vec!["Concentration", "Y1"]);
    assert_eq!(col_tbl.data_sets[0].cells[0][0].active_number(), Some(1.0));
    assert_eq!(col_out.data_sheet.exclusion_notes.len(), 1);
    assert_eq!(col_out.data_sheet.exclusion_notes[0].coord, CellCoord::new(1, 1, 0));

    let srv_out = execute_select(&xy_sheet, &[], TableKind::Survival, &ctx_one).unwrap();
    let s_tbl = as_survival(&srv_out.data_sheet);
    assert_eq!(
        (s_tbl.time_title.as_str(), s_tbl.times[2].active_number(), s_tbl.cohorts.len(), s_tbl.cohorts[0].title.as_str()),
        ("Concentration", Some(3.0), 1, "Y1")
    );

    assert!(!execute_select(&xy_sheet, &[], TableKind::Contingency, &TransformContext::default()).unwrap().warnings.is_empty());

    // Survival -> Xy carries Survival.times into Xy.x_cells.
    let srv_sheet = survival_sheet("srv-proj", "Days", "Event", &[(7.0, 1.0), (14.0, 0.0)]);
    let xy_from_srv = execute_select(&srv_sheet, &[], TableKind::Xy, &TransformContext::default()).unwrap();
    let xsrv = as_xy(&xy_from_srv.data_sheet);
    assert_eq!(
        (xsrv.x_title.as_str(), xsrv.x_value_at(0), xsrv.x_value_at(1), xsrv.data_sets[0].title.as_str()),
        ("Days", Some(7.0), Some(14.0), "Event")
    );
}

#[test]
fn audit_61_prune_rows_remaps_and_prunes_exclusion_notes() {
    let mut s = col_nums("prune-notes", &[("A", &[10.0, 20.0, 30.0, 40.0, 50.0, 60.0])]);
    for (r, tag, msg) in [(2, "qc2", "bin 1 first"), (3, "qc3", "bin 1 second"), (4, "qc4", "row 4 outlier")] {
        add_excl(&mut s, CellCoord::new(r, 0, 0), tag, msg);
    }
    let ctx = TransformContext::default();

    let nth = execute_prune(&s, PruneMethod::EveryNth(2), &ctx).unwrap();
    assert_eq!(
        nth.data_sheet.exclusion_notes.iter().map(|n| (n.coord, n.reason_tag.as_str())).collect::<Vec<_>>(),
        vec![(CellCoord::new(1, 0, 0), "qc2"), (CellCoord::new(2, 0, 0), "qc4")]
    );

    let binned = execute_prune(&s, PruneMethod::AverageBins(2), &ctx).unwrap();
    assert_eq!(
        binned.data_sheet.exclusion_notes.iter().map(|n| (n.coord, n.reason_tag.as_str())).collect::<Vec<_>>(),
        vec![(CellCoord::new(1, 0, 0), "qc2")]
    );
}

#[test]
fn audit_77_import_insert_rows_shifts_exclusion_notes_down() {
    let mut s = col_sheet("imp-notes", &[("A", &[num(1.0), excl(99.0), num(3.0)])]);
    add_excl(&mut s, CellCoord::new(1, 0, 0), "qc", "row 1 artifact");
    let spec = clipboard_spec(PlacementMode::InsertRows, CellCoord::new(1, 0, 0), ImportFilterSpec::default());
    import_csv(&mut s, "100\n200\n", &spec).unwrap();
    assert_eq!(s.exclusion_notes.len(), 1);
    assert_eq!(s.exclusion_notes[0].coord, CellCoord::new(3, 0, 0));
    let cell = s.cell(CellCoord::new(3, 0, 0)).unwrap();
    assert!(cell.excluded && cell.value.finite_f64() == Some(99.0));
}

#[test]
fn audit_94_column_title_numeric_hook_uses_doc_parser() {
    let mut src = col_nums("src-hook", &[("[I] = 10 nM", &[20.0, 30.0])]);
    let ctx = TransformContext::default();
    let hook = NormalizeAnchor::Hooked(HookSource::ColumnTitleValue { data_sheet_id: src.id.clone(), data_set_index: 0 });

    let ok = execute_normalize(&src, &NormalizeAnchor::FixedValue(0.0), &hook, false, false, &ctx).unwrap();
    assert_approx_eq(as_col(&ok.data_sheet).data_sets[0].cells[0][0].active_number().unwrap(), 2.0, 1e-12, 0.0, "hook = 10");

    // Rejects biological identifiers carrying numbers.
    for bad_title in ["Inhibitor-10 nM", "IL-6 10 ng/mL", "CO2 5%"] {
        as_col_mut(&mut src).data_sets[0].title = String::from(bad_title);
        let err = execute_normalize(&src, &NormalizeAnchor::FixedValue(0.0), &hook, false, false, &ctx).unwrap_err();
        assert!(matches!(err, TransformError::MissingHook { .. }), "title `{bad_title}` should reject");
    }
}

#[test]
fn rv_19_permuted_block_rejects_huge_block_sizes_without_abort() {
    let two_arms = vec![GroupAllocationWeight::new("Control"), GroupAllocationWeight::new("Treatment")];
    let one_arm = vec![GroupAllocationWeight::new("OnlyArm")];

    for (id, n_subj, arms, block_sizes) in [
        ("huge-1e9", 12, two_arms.clone(), vec![1_000_000_000_usize]),
        ("huge-1e15", 12, two_arms.clone(), vec![1_000_000_000_000_000_usize]),
        ("huge-max", 12, two_arms.clone(), vec![(usize::MAX / 2) & !1_usize]),
        ("single-1e15", 8, one_arm, vec![1_000_000_000_000_000_usize]),
        ("mixed-huge", 8, two_arms.clone(), vec![4, 1_000_000_000]),
    ] {
        let cfg = SubjectRandomizationConfig::from_subject_count(id, id, n_subj, arms, AllocationScheme::PermutedBlock { block_sizes }, 2026);
        assert!(matches!(randomize_subjects_to_groups(&cfg), Err(TransformError::InvalidSpec { .. })), "{id}");
    }

    let ok_cfg = SubjectRandomizationConfig::from_subject_count(
        "rv19-ok",
        "Valid",
        12,
        two_arms,
        AllocationScheme::PermutedBlock { block_sizes: vec![4, 6] },
        42,
    );
    assert_eq!(randomize_subjects_to_groups(&ok_cfg).unwrap().data_sheet.archetype.row_count(), 12);
}

#[test]
fn rv_25_simulate_xy_handles_isolated_poles_and_large_poisson_lambda() {
    // 1. Michaelis-Menten touching x = -Km (-2.0) emits Empty at the pole and finite Y elsewhere.
    let params = vec![(String::from("Vmax"), 100.0), (String::from("Km"), 2.0)];
    let mm_sheet = simulate_xy_sheet(
        "rv25-mm",
        "MM With Pole",
        11,
        &XySimulationSpec {
            row_count: 5,
            replicates: 2,
            x_min: -2.0,
            x_max: 6.0,
            equation_id: "michaelis_menten",
            parameters: &params,
            noise: SimulationNoise::None,
        },
    )
    .unwrap();
    let mm_xy = as_xy(&mm_sheet);
    assert_eq!((mm_xy.row_count(), mm_xy.x_value_at(0)), (5, Some(-2.0)));
    assert_eq!((&mm_xy.data_sets[0].cells[0][0].value, &mm_xy.data_sets[0].cells[0][1].value), (&CellValue::Empty, &CellValue::Empty));
    for (r, exp) in [(1, 0.0), (2, 50.0), (3, 200.0 / 3.0), (4, 75.0)] {
        assert_approx(mm_xy.data_sets[0].cells[r][0].active_number().unwrap(), exp, 1e-12);
    }

    // Custom formula with interior pole at x = 1.0.
    let custom = simulate_xy_sheet(
        "rv25-cust",
        "Custom Pole",
        3,
        &XySimulationSpec {
            row_count: 3,
            replicates: 1,
            x_min: 0.0,
            x_max: 2.0,
            equation_id: "expr: 10 / (X - 1)",
            parameters: &[],
            noise: SimulationNoise::None,
        },
    )
    .unwrap();
    let c_xy = as_xy(&custom);
    assert_approx(c_xy.data_sets[0].cells[0][0].active_number().unwrap(), -10.0, 1e-12);
    assert_eq!(c_xy.data_sets[0].cells[1][0].value, CellValue::Empty);
    assert_approx(c_xy.data_sets[0].cells[2][0].active_number().unwrap(), 10.0, 1e-12);

    // Scalar pole, all-pole sheet, and unknown equation still error.
    assert!(matches!(evaluate_equation("michaelis_menten", -2.0, &params), Err(TransformError::EvalError { .. })));
    assert!(matches!(
        simulate_xy_sheet(
            "rv25-all-pole",
            "All Pole",
            1,
            &XySimulationSpec {
                row_count: 1,
                replicates: 2,
                x_min: -2.0,
                x_max: -2.0,
                equation_id: "michaelis_menten",
                parameters: &params,
                noise: SimulationNoise::None,
            },
        ),
        Err(TransformError::EvalError { .. })
    ));
    assert!(matches!(
        simulate_xy_sheet(
            "rv25-bad-eq",
            "Unknown",
            1,
            &XySimulationSpec {
                row_count: 3,
                replicates: 1,
                x_min: 0.0,
                x_max: 2.0,
                equation_id: "no_such_model",
                parameters: &[],
                noise: SimulationNoise::None,
            },
        ),
        Err(TransformError::UnknownEquation { .. })
    ));

    // 2. Large Poisson lambda (> 1e15) succeeds via asymptotic normal count approximation.
    let lambda_big = 4.0e16_f64;
    let pois = simulate_xy_sheet(
        "rv25-pois",
        "Large Poisson",
        99,
        &XySimulationSpec {
            row_count: 1,
            replicates: 256,
            x_min: 1.0,
            x_max: 1.0,
            equation_id: "linear",
            parameters: &[(String::from("slope"), 0.0), (String::from("intercept"), lambda_big)],
            noise: SimulationNoise::Poisson,
        },
    )
    .unwrap();
    let draws: Vec<f64> = as_xy(&pois).data_sets[0].cells[0].iter().filter_map(Cell::active_number).collect();
    assert_eq!(draws.len(), 256);
    assert!(draws.iter().all(|&v| v.is_finite() && v >= 0.0 && v.fract() == 0.0));
    let mean_draw = draws.iter().sum::<f64>() / (draws.len() as f64);
    let se_mean = lambda_big.sqrt() / (draws.len() as f64).sqrt();
    assert!((mean_draw - lambda_big).abs() <= 5.0 * se_mean, "mean {mean_draw} drifted from {lambda_big} (SE={se_mean})");
}

#[test]
fn rv_s2_savitzky_golay_edge_interior_cubic_consistency_and_nanomolar_conditioning() {
    // 1. Short series (n = 6 < width) preserves cubics under SavitzkyGolay7 and SavitzkyGolay9.
    let short_cubic: Vec<(f64, f64)> = (0..6)
        .map(|i| {
            let x = i as f64;
            (x, 1.25 * x.powi(3) - 3.0 * x.powi(2) + 2.0 * x + 4.0)
        })
        .collect();
    for method in [SmoothMethod::SavitzkyGolay7, SmoothMethod::SavitzkyGolay9] {
        for (&(_, y_true), &(_, y_hat)) in short_cubic.iter().zip(smooth_xy(&short_cubic, method).unwrap().iter()) {
            assert_approx(y_hat, y_true, 1e-10);
        }
    }

    // 2. Nanomolar X spacing (dx = 1e-10) preserves exact cubic order.
    let nanomolar_cubic: Vec<(f64, f64)> = (0..11)
        .map(|i| {
            let u = (i as f64) - 5.0;
            ((i as f64) * 1e-10, 0.4 * u.powi(3) - 1.1 * u.powi(2) + 0.7 * u + 2.5)
        })
        .collect();
    for method in [SmoothMethod::SavitzkyGolay5, SmoothMethod::SavitzkyGolay7, SmoothMethod::SavitzkyGolay9] {
        for (&(_, y_true), &(_, y_hat)) in nanomolar_cubic.iter().zip(smooth_xy(&nanomolar_cubic, method).unwrap().iter()) {
            assert_approx(y_hat, y_true, 1e-9);
        }
    }

    // 3. Exact Gorry (1990) Table I 5-point cubic boundary convolution weights:
    //    i = 0: [69, 4, -6, 4, -1] / 70; i = 1: [2, 27, 12, -8, 2] / 35; i = 2: [-3, 12, 17, 12, -3] / 35.
    let ys = [3.0, -1.0, 4.0, 1.0, 5.0];
    let pts: Vec<(f64, f64)> = ys.iter().enumerate().map(|(i, &y)| (i as f64, y)).collect();
    let sg5 = smooth_xy(&pts, SmoothMethod::SavitzkyGolay5).unwrap();
    let expected = [
        (69.0 * ys[0] + 4.0 * ys[1] - 6.0 * ys[2] + 4.0 * ys[3] - ys[4]) / 70.0,
        (2.0 * ys[0] + 27.0 * ys[1] + 12.0 * ys[2] - 8.0 * ys[3] + 2.0 * ys[4]) / 35.0,
        (-3.0 * ys[0] + 12.0 * ys[1] + 17.0 * ys[2] + 12.0 * ys[3] - 3.0 * ys[4]) / 35.0,
    ];
    for (i, exp) in expected.into_iter().enumerate() {
        assert_approx(sg5[i].1, exp, 1e-12);
    }
}

#[test]
fn rv59_duplicate_selected_data_sets_deduplicate_preserving_order() {
    let mut s = xy_single("xy-dup-sel", &[1.0, 2.0], &[&[100.0, 1000.0], &[10.0, 20.0], &[50.0, 100.0]]);
    if let TableArchetype::Xy(xy) = &mut s.archetype {
        for (i, t) in ["ColA", "ColB", "ColC"].into_iter().enumerate() {
            xy.data_sets[i].title = String::from(t);
        }
    }

    // 1. Math Log10 with [0, 0] applies log10 once (100 -> 2, 1000 -> 3), leaving col 1 untouched.
    let dup0 = TransformContext { selected_data_sets: vec![0, 0], ..TransformContext::default() };
    let math_out = execute_math_transform(
        &s,
        None,
        Some(&MathTransformOp::Preset(MathTransformPreset::Log10)),
        ErrorPropagationMode::FirstOrderDeltaMethod,
        &dup0,
    )
    .expect("math log10");
    let math_xy = as_xy(&math_out.data_sheet);
    assert_approx(math_xy.data_sets[0].cells[0][0].active_number().unwrap(), 2.0, 1e-12);
    assert_approx(math_xy.data_sets[0].cells[1][0].active_number().unwrap(), 3.0, 1e-12);
    assert_approx(math_xy.data_sets[1].cells[0][0].active_number().unwrap(), 10.0, 1e-12);

    // 2. Baseline subtraction with [0, 0] subtracts constant 25 once (100 -> 75, not 50).
    let base_out = execute_remove_baseline_kind(&s, &BaselineKind::Constant(25.0), BaselineOperation::Difference, &dup0).expect("baseline");
    let base_xy = as_xy(&base_out.data_sheet);
    assert_approx(base_xy.data_sets[0].cells[0][0].active_number().unwrap(), 75.0, 1e-12);
    assert_approx(base_xy.data_sets[0].cells[1][0].active_number().unwrap(), 975.0, 1e-12);

    // 3. Normalize per-dataset with [2, 0, 2] normalizes each unique selected column once (4 anchor scalars).
    let order_ctx = TransformContext { selected_data_sets: vec![2, 0, 2], ..TransformContext::default() };
    let norm_out = execute_normalize(&s, &NormalizeAnchor::FixedValue(0.0), &NormalizeAnchor::FixedValue(50.0), true, true, &order_ctx).unwrap();
    assert_eq!(norm_out.scalars.len(), 4);
    let norm_xy = as_xy(&norm_out.data_sheet);
    assert_approx(norm_xy.data_sets[2].cells[0][0].active_number().unwrap(), 100.0, 1e-12);
    assert_approx(norm_xy.data_sets[0].cells[0][0].active_number().unwrap(), 200.0, 1e-12);
    assert_approx(norm_xy.data_sets[1].cells[0][0].active_number().unwrap(), 10.0, 1e-12);

    // 4. SelectAndTransform with [2, 0, 2, 0] preserves first-occurrence order [ColC, ColA] and rejects OOB.
    let sel_ctx = TransformContext { selected_data_sets: vec![2, 0, 2, 0], ..TransformContext::default() };
    let sel_out = execute_select(&s, &[], TableKind::Xy, &sel_ctx).unwrap();
    assert_eq!(as_xy(&sel_out.data_sheet).data_sets.iter().map(|d| d.title.as_str()).collect::<Vec<_>>(), vec!["ColC", "ColA"]);

    let oob_ctx = TransformContext { selected_data_sets: vec![0, 3], ..TransformContext::default() };
    assert!(matches!(execute_select(&s, &[], TableKind::Xy, &oob_ctx), Err(TransformError::InvalidSpec { .. })));
}

#[test]
fn rv60_baseline_negative_divisor_reorders_upper_lower_and_iqr_bounds() {
    let ctx = TransformContext::default();
    let tol = (1e-12, 0.0);

    // 1. UpperLowerLimits [Mean=10, Lower=8, Upper=16] with negative baseline -2.0 sorts bounds cleanly.
    let ul_sheet = xy_3sub_clean("xy-ul", SubcolumnMode::UpperLowerLimits, &[1.0], &[("A", &[[Some(10.0), Some(8.0), Some(16.0)]])]);
    for (op, exp) in [
        (BaselineOperation::Ratio, [-5.0, -8.0, -4.0]),
        (BaselineOperation::PercentChange, [-600.0, -900.0, -500.0]),
        (BaselineOperation::FractionalChange, [-6.0, -9.0, -5.0]),
    ] {
        let out = execute_remove_baseline_kind(&ul_sheet, &BaselineKind::Constant(-2.0), op, &ctx).unwrap();
        let row = &as_xy(&out.data_sheet).data_sets[0].cells[0];
        assert_cells_3(row, exp.map(SubExp::Num), tol, &format!("UL {op:?}"));
        let bounds = SubcolumnMode::UpperLowerLimits.explicit_bounds(row).expect("ordered explicit bounds");
        assert!(bounds.lower <= bounds.center && bounds.center <= bounds.upper);
    }

    // 2. MedianIqr [Median=12, Q1=6, Q3=18] divided by -3.0 -> [-4, -6, -2].
    let iqr_sheet = xy_3sub_clean("xy-iqr", SubcolumnMode::MedianIqr, &[1.0], &[("A", &[[Some(12.0), Some(6.0), Some(18.0)]])]);
    let iqr_out = execute_remove_baseline_kind(&iqr_sheet, &BaselineKind::Constant(-3.0), BaselineOperation::Ratio, &ctx).unwrap();
    assert_cells_3(&as_xy(&iqr_out.data_sheet).data_sets[0].cells[0], [-4.0, -6.0, -2.0].map(SubExp::Num), tol, "MedianIqr ratio");
}

#[test]
fn rv63_materialize_x_preserves_excluded_value_and_mask_across_math_and_prune() {
    let ctx = TransformContext::default();

    // 1. DateOrElapsedTime with excluded X cells preserves transformed values & masks across Math and Prune.
    let mut xy_time =
        XyTable::new_with_x_mode(XColumnMode::DateOrElapsedTime { unit_label: String::from("min") }, SubcolumnMode::Single, 1, 4).unwrap();
    xy_time.x_cells = vec![vec![num(10.0)], vec![excl(100.0)], vec![excl(200.0)], vec![num(1000.0)]].into();
    xy_time.data_sets[0].cells = vec![vec![num(50.0)], vec![excl(500.0)], vec![num(600.0)], vec![num(5000.0)]].into();
    let time_sheet = sheet("xy-time", TableArchetype::Xy(xy_time));

    let math_out = execute_math_transform(
        &time_sheet,
        Some(&MathTransformOp::Preset(MathTransformPreset::Log10)),
        Some(&MathTransformOp::UserExpression(String::from("Y / X"))),
        ErrorPropagationMode::FirstOrderDeltaMethod,
        &ctx,
    )
    .unwrap();
    let math_xy = as_xy(&math_out.data_sheet);
    assert_eq!((&math_xy.x_cells[0][0], &math_xy.x_cells[1][0], &math_xy.x_cells[3][0]), (&num(1.0), &excl(2.0), &num(3.0)));
    assert_eq!(math_xy.data_sets[0].cells[1][0], excl(5.0));

    let bin1_xy = as_xy(&execute_prune(&time_sheet, PruneMethod::AverageBins(1), &ctx).unwrap().data_sheet).clone();
    assert_eq!((&bin1_xy.x_cells[0][0], &bin1_xy.x_cells[1][0], &bin1_xy.x_cells[2][0]), (&num(10.0), &excl(100.0), &excl(200.0)));

    let mut xy_all_excl =
        XyTable::new_with_x_mode(XColumnMode::DateOrElapsedTime { unit_label: String::from("s") }, SubcolumnMode::Single, 1, 2).unwrap();
    xy_all_excl.x_cells = vec![vec![excl(100.0)], vec![excl(200.0)]].into();
    xy_all_excl.data_sets[0].cells = vec![vec![num(10.0)], vec![num(30.0)]].into();
    let bin2_out = execute_prune(&sheet("xy-excl", TableArchetype::Xy(xy_all_excl)), PruneMethod::AverageBins(2), &ctx).unwrap();
    let bin2_xy = as_xy(&bin2_out.data_sheet);
    assert_eq!((&bin2_xy.x_cells[0][0], &bin2_xy.data_sets[0].cells[0][0]), (&excl(150.0), &num(20.0)));

    // 2. GeneratedSequence with an excluded X slot preserves both sequence value and exclusion mask.
    let mut xy_seq = XyTable::new_with_x_mode(
        XColumnMode::GeneratedSequence { start: 10.0, step: 10.0, progression: SequenceProgression::Arithmetic },
        SubcolumnMode::Single,
        1,
        3,
    )
    .unwrap();
    xy_seq.x_cells = vec![
        vec![Cell { value: CellValue::Empty, excluded: false }],
        vec![Cell { value: CellValue::Empty, excluded: true }],
        vec![Cell { value: CellValue::Empty, excluded: false }],
    ]
    .into();
    xy_seq.data_sets[0].cells = vec![vec![num(1.0)], vec![num(2.0)], vec![num(3.0)]].into();
    let seq_math = execute_math_transform(
        &sheet("xy-seq", TableArchetype::Xy(xy_seq)),
        Some(&MathTransformOp::UserExpression(String::from("X * 2"))),
        None,
        ErrorPropagationMode::FirstOrderDeltaMethod,
        &ctx,
    )
    .unwrap();
    let seq_xy = as_xy(&seq_math.data_sheet);
    assert_eq!((&seq_xy.x_cells[0][0], &seq_xy.x_cells[1][0], &seq_xy.x_cells[2][0]), (&num(20.0), &excl(40.0), &num(60.0)));
}

#[test]
fn rv64_average_bins_rejects_survival_table_while_row_decimation_succeeds() {
    let ctx = TransformContext::default();
    let s = survival_sheet("srv-1", "", "", &[(2.0, 1.0), (4.0, 0.0), (6.0, 1.0), (8.0, 0.0)]);

    assert!(matches!(execute_prune(&s, PruneMethod::AverageBins(2), &ctx), Err(TransformError::IncompatibleTable { kind: TableKind::Survival, .. })));
    assert!(matches!(
        execute_transform(&s, &TransformAnalysisSpec::PruneRows { every_k_rows: 2, average_window: true }, &ctx),
        Err(TransformError::IncompatibleTable { kind: TableKind::Survival, .. })
    ));

    let decimated = execute_transform(&s, &TransformAnalysisSpec::PruneRows { every_k_rows: 2, average_window: false }, &ctx).unwrap();
    let obs = as_survival(&decimated.data_sheet).cohort_observations(0).unwrap();
    assert_eq!(obs.iter().map(|o| o.status).collect::<Vec<_>>(), vec![SurvivalStatus::Event, SurvivalStatus::Event]);
}

#[test]
fn cb079_cb169_cb170_simulate_param_validation_baseline_column_drop_and_1based_warnings() {
    // CB-079: misspelled/unknown parameter names are rejected cleanly with recognized aliases listed.
    let typo_err = simulate_xy_sheet(
        "sim-typo",
        "Typo",
        1,
        &XySimulationSpec {
            row_count: 3,
            replicates: 1,
            x_min: -7.0,
            x_max: -5.0,
            equation_id: "hill_4pl",
            parameters: &[
                (String::from("Bottom"), 10.0),
                (String::from("Tpo"), 90.0),
                (String::from("LogEC50"), -6.0),
                (String::from("Hilslope"), 3.0),
            ],
            noise: SimulationNoise::None,
        },
    )
    .unwrap_err();
    let msg = typo_err.to_string();
    assert!(msg.contains("Tpo") && msg.contains("Hilslope"), "unexpected err: {msg}");

    // CB-169 & CB-170: RemoveBaseline skips & drops explicit baseline column and reports 1-based row + title warnings.
    let src = col_sheet(
        "col-bl",
        &[
            ("Base", &[num(10.0), num(0.0), num(20.0), empty()]),
            ("A", &[num(20.0), num(5.0), num(40.0), num(99.0)]),
            ("B", &[num(30.0), num(6.0), num(60.0), num(120.0)]),
        ],
    );
    let out = execute_transform(
        &src,
        &TransformAnalysisSpec::RemoveBaseline {
            baseline_columns: vec![0],
            operation: BaselineOperation::Ratio,
            baseline_kind: None,
            retain_unselected_columns: false,
        },
        &TransformContext::default(),
    )
    .unwrap();
    let TableArchetype::Column(res_col) = &out.data_sheet.archetype else { panic!("expected Column") };
    assert_eq!(res_col.data_sets.iter().map(|d| d.title.as_str()).collect::<Vec<_>>(), vec!["A", "B"]);
    assert!(out.warnings.iter().all(|w| !w.contains("\"Base\"")), "unexpected baseline self-warning: {:?}", out.warnings);
    assert!(out.warnings.iter().any(|w| w.contains("row 2 of \"A\"") && w.contains("baseline=0")));
    assert!(out.warnings.iter().any(|w| w.contains("row 4 of \"A\"") && w.contains("missing baseline")));
}

#[test]
fn simulate_xy_reports_skipped_observations_on_partial_eval_failure() {
    use curvebook_transform::simulate_xy_sheet_with_report;

    // CB-251: Michaelis-Menten with Vmax=10, Km=1 over X = -2..=2 (5 rows) has a pole at X = -1.
    let params = vec![(String::from("Vmax"), 10.0), (String::from("Km"), 1.0)];
    let rep = simulate_xy_sheet_with_report(
        "cb251",
        "MM Pole",
        7,
        &XySimulationSpec {
            row_count: 5,
            replicates: 1,
            x_min: -2.0,
            x_max: 2.0,
            equation_id: "michaelis_menten",
            parameters: &params,
            noise: SimulationNoise::None,
        },
    )
    .unwrap();
    assert_eq!(rep.skipped_rows, 1);
    assert_eq!(rep.skipped_observations, 1);
    assert_eq!(rep.warnings.len(), 1);
    assert!(rep.warnings[0].contains("Skipped 1") && rep.warnings[0].contains("denominator"), "got {:?}", rep.warnings);

    // Also verify execute_transform(Simulate) propagates warnings.
    let dummy = col_sheet("dummy", &[("A", &[num(1.0)])]);
    let out = execute_transform(
        &dummy,
        &TransformAnalysisSpec::Simulate {
            seed: 7,
            row_count: 5,
            replicates: 1,
            x_min: -2.0,
            x_max: 2.0,
            equation_id: String::from("michaelis_menten"),
            parameters: params,
            noise: SimulationNoise::None,
            simulation_mode: None,
        },
        &TransformContext::default(),
    )
    .unwrap();
    assert_eq!(out.warnings.len(), 1);
    assert!(out.warnings[0].contains("Skipped 1"));
}

#[test]
fn hill_4pl_zero_slope_continuous_at_zero_dose() {
    // CB-252: HillSlope = 0 gives Y = 0.5 * (Bottom + Top) = 50 for all X >= 0 including X = 0.
    let params = vec![(String::from("Bottom"), 0.0), (String::from("Top"), 100.0), (String::from("EC50"), 1.0), (String::from("HillSlope"), 0.0)];
    let sheet = simulate_xy_sheet(
        "cb252",
        "Hill0",
        1,
        &XySimulationSpec {
            row_count: 3,
            replicates: 1,
            x_min: 0.0,
            x_max: 2.0,
            equation_id: "hill_4pl",
            parameters: &params,
            noise: SimulationNoise::None,
        },
    )
    .unwrap();
    let xy = as_xy(&sheet);
    for r in 0..3 {
        assert_approx(xy.data_sets[0].cells[r][0].active_number().unwrap(), 50.0, 1e-12);
    }
}

#[test]
fn random_sample_rows_generated_x_respects_exclusions_and_overflow() {
    use curvebook_doc::{Cell, DataSheet, SequenceProgression, SubcolumnMode, XColumnMode, XyTable};
    use curvebook_transform::{RowSampleConfig, random_sample_rows_with_population};

    let cfg = |sample_size: usize| RowSampleConfig {
        sample_size,
        seed: 1,
        stratify_column: None,
        proportional_allocation: false,
        output_id: None,
        output_title: None,
    };

    // CB-253 (a): generated arithmetic X = [1, 2, 3] with row 1 excluded and no Y values.
    let mut xy = XyTable::new_with_x_mode(
        XColumnMode::GeneratedSequence { start: 1.0, step: 1.0, progression: SequenceProgression::Arithmetic },
        SubcolumnMode::Single,
        1,
        3,
    )
    .unwrap();
    xy.x_cells = vec![vec![Cell::empty()], vec![Cell::excluded_number(2.0)], vec![Cell::empty()]].into();
    let sheet = DataSheet::new("gen-excl", "Gen Excl", TableArchetype::Xy(xy)).unwrap();

    // Requesting 3 rows must fail because only 2 rows are eligible (row 1 is excluded).
    assert!(random_sample_rows_with_population(&sheet, &cfg(3)).is_err(), "must reject sample_size=3 when middle generated X is excluded");
    let (sampled, pop) = random_sample_rows_with_population(&sheet, &cfg(2)).unwrap();
    assert_eq!(pop, 2);
    let TableArchetype::Xy(s_xy) = &sampled.archetype else { panic!("expected Xy") };
    assert_eq!(s_xy.row_count(), 2);

    // CB-253 (b): geometric sequence overflowing after row 0 -> only 1 eligible row.
    let xy_ovf = XyTable::new_with_x_mode(
        XColumnMode::GeneratedSequence { start: 1e200, step: 1e200, progression: SequenceProgression::Geometric },
        SubcolumnMode::Single,
        1,
        3,
    )
    .unwrap();
    let sheet_ovf = DataSheet::new("gen-ovf", "Gen Ovf", TableArchetype::Xy(xy_ovf)).unwrap();
    assert!(random_sample_rows_with_population(&sheet_ovf, &cfg(2)).is_err(), "must reject sample_size=2 when only 1 generated X value is finite");
    let (_, pop_ovf) = random_sample_rows_with_population(&sheet_ovf, &cfg(1)).unwrap();
    assert_eq!(pop_ovf, 1);
}
