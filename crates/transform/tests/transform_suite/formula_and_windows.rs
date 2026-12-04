//! Formula grammar, window clauses (`OVER`, `WHERE`, `ORDER BY`, `ROWS`), conditional aggregates,
//! DAG dependency tracking, Unicode lexer diagnostics, iterative AST drop, Kleene 3-valued logic,
//! and derived-column `SelectAndTransform` formulas.

use curvebook_doc::{
    Cell, CellCoord, DataSheet, DerivedColumnFormula, ImportFilterSpec, ImportLinkSpec, ImportPlacementSpec, InfoSheet, InternalLinkKind, LinkSource,
    MultipleVariablesTable, PlacementMode, ResultCell, ResultTab, ResultTabKind, SheetCellRange, SheetId, TableArchetype, TableKind,
    TransformAnalysisSpec,
};
use curvebook_transform::{
    BinaryOp, DependencyTarget, Expr, FormulaValue, ImportPipelineOptions, ImportSourcePayload, ScalarEnv, SelectRule, TransformContext,
    TransformError, UnaryOp, apply_import_link_pipeline, eval_scalar_expr, evaluate_calculated_variables, evaluate_data_sheet_calculated_variables,
    evaluate_formula_for_sheet, execute_select, execute_select_with_derived, execute_transform, extract_dependencies, parse_formula,
    validate_no_formula_cycle,
};

use crate::common::{
    ExpectVal::{self, Missing, Num},
    FormulaInfoCase, RowCheck, as_mv, as_mv_mut, as_xy, assert_approx, assert_formula_first, assert_formula_rows, clipboard_spec, col_empty,
    col_nums, empty, excl, info_with_numbers, mv_empty, mv_sheet, mv_table, num, result_sheet_with_tab, sheet, str_vec, txt, xy_single,
};

fn build_assay_mv_sheet() -> (DataSheet, InfoSheet) {
    // 8 rows across Batch A (rows 0..4) and Batch B (rows 4..8); row 3 Excluded Response=999, row 7 Empty Note.
    let s = mv_sheet(
        "mv-r63",
        &[
            ("Batch", &[txt("A"), txt("A"), txt("A"), txt("A"), txt("B"), txt("B"), txt("B"), txt("B")]),
            ("Role", &[txt("Ctrl"), txt("Ctrl"), txt("Trt"), txt("Trt"), txt("Ctrl"), txt("Trt"), txt("Trt"), txt("Trt")]),
            ("Time", &[num(3.0), num(1.0), num(2.0), num(4.0), num(2.0), num(1.0), num(3.0), num(4.0)]),
            ("Response", &[num(20.0), num(10.0), num(45.0), excl(999.0), num(100.0), num(150.0), num(250.0), num(300.0)]),
            ("Flag", &[num(1.0), num(1.0), num(1.0), num(0.0), num(1.0), num(0.0), num(1.0), num(1.0)]),
            ("Note", &[txt("ok"), txt("ok"), txt("hi"), txt("bad"), txt("ok"), txt("skip"), txt("hi"), empty()]),
        ],
    );
    (s, info_with_numbers("info-r63", &[("WinWidth", 1.0)]))
}

#[test]
fn r63_window_over_where_aggregates_and_non_destructive_filtering() {
    let (s, _) = build_assay_mv_sheet();

    // 1. All three non-destructive WHERE / FILTER window syntaxes emit identical per-batch Ctrl means across all 8 rows.
    let ctrl_rows: Vec<(usize, ExpectVal)> = (0..8).map(|r| (r, Num(if r < 4 { 15.0 } else { 100.0 }))).collect();
    for expr in [
        "mean(Response) FILTER (WHERE Role == \"Ctrl\") OVER (PARTITION BY Batch)",
        "mean(Response) WHERE Role == \"Ctrl\" OVER (PARTITION BY Batch)",
        "mean(Response) OVER (PARTITION BY Batch WHERE Role == \"Ctrl\")",
    ] {
        assert_eq!(evaluate_formula_for_sheet(expr, &s, None).unwrap().len(), 8);
        assert_formula_rows(&s, None, expr, &ctrl_rows, 1e-12);
    }

    // 2. Arithmetic composition + all aggregate functions across partitions.
    let expected_sd_a = ((5.0_f64.powi(2) + 15.0_f64.powi(2) + 20.0_f64.powi(2)) / 2.0).sqrt();
    let cases: &[(&str, &[RowCheck])] = &[
        (
            "Response / mean(Response) FILTER (WHERE Role == \"Ctrl\") OVER (PARTITION BY Batch)",
            &[(0, Num(20.0 / 15.0)), (1, Num(10.0 / 15.0)), (2, Num(45.0 / 15.0)), (3, Missing), (5, Num(1.5)), (7, Num(3.0))],
        ),
        ("sum(Response) OVER (PARTITION BY Batch)", &[(0, Num(75.0)), (4, Num(800.0))]),
        ("count(Response) OVER (PARTITION BY Batch)", &[(0, Num(3.0)), (4, Num(4.0))]),
        ("sd(Response) OVER (PARTITION BY Batch)", &[(1, Num(expected_sd_a))]),
        ("sem(Response) OVER (PARTITION BY Batch)", &[(1, Num(expected_sd_a / 3.0_f64.sqrt()))]),
        ("median(Response) OVER (PARTITION BY Batch)", &[(2, Num(20.0)), (5, Num(200.0))]),
        ("iqr(Response) OVER (PARTITION BY Batch)", &[(0, Num(35.0)), (6, Num(175.0))]),
        ("iqr(Response, 7) OVER (PARTITION BY Batch)", &[(0, Num(17.5)), (6, Num(125.0))]),
        ("max_col(Response) OVER (PARTITION BY Batch) - min_col(Response) OVER (PARTITION BY Batch)", &[(0, Num(35.0)), (7, Num(200.0))]),
    ];
    for &(expr, checks) in cases {
        assert_formula_rows(&s, None, expr, checks, 1e-12);
    }
}

#[test]
fn r63_window_order_by_and_rows_frame_bounds() {
    let (s, info) = build_assay_mv_sheet();
    let cases: &[FormulaInfoCase<'_>] = &[
        (
            "sum(Response) OVER (PARTITION BY Batch ORDER BY Time ROWS UNBOUNDED PRECEDING)",
            false,
            &[(1, Num(10.0)), (2, Num(55.0)), (0, Num(75.0)), (3, Num(75.0)), (5, Num(150.0)), (4, Num(250.0)), (6, Num(500.0)), (7, Num(800.0))],
        ),
        (
            "mean(Response) OVER (PARTITION BY Batch ORDER BY Time ROWS BETWEEN Info(\"WinWidth\") PRECEDING AND 1 FOLLOWING)",
            true,
            &[(5, Num(125.0)), (4, Num(500.0 / 3.0)), (6, Num(650.0 / 3.0)), (7, Num(275.0))],
        ),
        (
            "sum(Response) OVER (PARTITION BY Batch ORDER BY Time ROWS BETWEEN 2 PRECEDING AND 1 PRECEDING)",
            false,
            &[(5, Missing), (4, Num(150.0)), (6, Num(250.0)), (7, Num(350.0))],
        ),
        ("count(Response) OVER (PARTITION BY Batch ORDER BY Time ROWS BETWEEN 2 PRECEDING AND 1 PRECEDING)", false, &[(5, Num(0.0))]),
        (
            "max_col(Response) OVER (PARTITION BY Batch ORDER BY Time ASC ROWS BETWEEN CURRENT ROW AND UNBOUNDED FOLLOWING)",
            false,
            &[(1, Num(45.0)), (2, Num(45.0)), (0, Num(20.0)), (3, Missing)],
        ),
    ];
    for &(expr, use_info, checks) in cases {
        assert_formula_rows(&s, use_info.then_some(&info), expr, checks, 1e-12);
    }

    // ORDER BY without explicit ROWS evaluates over the full partition (running frames require explicit ROWS):
    let ties = mv_sheet("ties", &[("T", &[num(1.0), num(2.0), num(2.0), num(3.0)]), ("V", &[num(10.0), num(20.0), num(30.0), num(40.0)])]);
    assert_formula_rows(&ties, None, "sum(V) OVER (ORDER BY T)", &[(0, Num(100.0)), (1, Num(100.0)), (2, Num(100.0)), (3, Num(100.0))], 1e-12);
    assert_formula_rows(
        &ties,
        None,
        "sum(V) OVER (ORDER BY T ROWS UNBOUNDED PRECEDING)",
        &[(0, Num(10.0)), (1, Num(30.0)), (2, Num(60.0)), (3, Num(100.0))],
        1e-12,
    );
}

#[test]
fn r63_row_wise_window_functions_center_standardize_rank_cum_lag_lead_diff_moving_avg() {
    let (s, _) = build_assay_mv_sheet();
    let mean_b_flag: f64 = 650.0 / 3.0;
    let sd_a = 325.0_f64.sqrt();

    assert_eq!(
        evaluate_formula_for_sheet("standardize(Response) OVER (PARTITION BY Batch)", &s, None).unwrap(),
        evaluate_formula_for_sheet("zscore(Response) OVER (PARTITION BY Batch)", &s, None).unwrap()
    );

    let cases: &[(&str, &[RowCheck])] = &[
        (
            "center(Response) WHERE Flag == 1 OVER (PARTITION BY Batch)",
            &[(0, Num(-5.0)), (1, Num(-15.0)), (2, Num(20.0)), (3, Missing), (4, Num(100.0 - mean_b_flag)), (5, Missing)],
        ),
        ("standardize(Response) OVER (PARTITION BY Batch)", &[(0, Num(-5.0 / sd_a)), (2, Num(20.0 / sd_a))]),
        ("center(Response) OVER (PARTITION BY Batch ORDER BY Time ROWS BETWEEN 1 PRECEDING AND CURRENT ROW)", &[(5, Num(0.0)), (4, Num(-25.0))]),
        ("row_number() OVER (PARTITION BY Batch ORDER BY Time ASC)", &[(1, Num(1.0)), (2, Num(2.0)), (0, Num(3.0)), (3, Num(4.0))]),
        ("rank(Response) OVER (PARTITION BY Batch ORDER BY Response DESC)", &[(2, Num(1.0)), (0, Num(2.0)), (1, Num(3.0)), (3, Missing)]),
        ("dense_rank() OVER (PARTITION BY Batch ORDER BY Role ASC)", &[(0, Num(1.0)), (1, Num(1.0)), (2, Num(2.0))]),
        (
            "cummean(Response) WHERE Flag == 1 OVER (PARTITION BY Batch ORDER BY Time)",
            &[(4, Num(100.0)), (5, Missing), (6, Num(175.0)), (7, Num(mean_b_flag))],
        ),
        ("lag(Response, 1) WHERE Flag == 1 OVER (PARTITION BY Batch ORDER BY Time)", &[(4, Missing), (5, Missing), (6, Num(100.0)), (7, Num(250.0))]),
        ("lead(Response, 1) OVER (PARTITION BY Batch ORDER BY Time)", &[(5, Num(100.0)), (4, Num(250.0)), (6, Num(300.0)), (7, Missing)]),
        ("diff(Response, 1) OVER (PARTITION BY Batch ORDER BY Time)", &[(5, Missing), (4, Num(-50.0)), (6, Num(150.0)), (7, Num(50.0))]),
        (
            "moving_avg(Response, 2) OVER (PARTITION BY Batch ORDER BY Time)",
            &[(1, Missing), (2, Num(27.5)), (0, Num(32.5)), (5, Missing), (4, Num(125.0))],
        ),
    ];
    for &(expr, checks) in cases {
        assert_formula_rows(&s, None, expr, checks, 1e-12);
    }
}

#[test]
fn r63_conditional_aggregates_spreadsheet_parity_and_window_composition() {
    let (s, _) = build_assay_mv_sheet();
    let expected_vals = [20.0, 10.0, 45.0, 100.0, 250.0, 300.0];
    let n = expected_vals.len() as f64;
    let sum: f64 = expected_vals.iter().sum();
    let mean = sum / n;
    let sd = (expected_vals.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / (n - 1.0)).sqrt();
    let sem = sd / n.sqrt();

    for (expr, exp) in [
        ("minif(Response, Flag == 1)", 10.0),
        ("minif(Flag == 1, Response)", 10.0),
        ("maxif(Response, Flag == 1)", 300.0),
        ("stdevif(Response, Flag == 1)", sd),
        ("sdif(Response, Flag == 1)", sd),
        ("stderrif(Response, Flag == 1)", sem),
        ("semif(Response, Flag == 1)", sem),
        ("sumif(Response, Flag == 1)", sum),
        ("meanif(Response, Flag == 1)", mean),
        ("countaif(Note, Flag == 1)", 5.0),
        ("countif(Response, Flag == 1)", 6.0),
        ("countif(Flag == 1)", 6.0),
    ] {
        assert_formula_first(&s, None, expr, Num(exp), 1e-12);
    }

    // Insufficient samples (< 2) returns Missing for stdevif/stderrif.
    for expr in ["stdevif(Response, Role == \"Ctrl\") OVER (PARTITION BY Batch)", "stderrif(Response, Role == \"Ctrl\") OVER (PARTITION BY Batch)"] {
        assert_formula_rows(&s, None, expr, &[(4, Missing)], 1e-12);
    }

    // Full composition with OVER, WHERE, and arithmetic.
    let mean_b_flag: f64 = 650.0 / 3.0;
    let sd_b_flag = (((mean_b_flag - 100.0).powi(2) + (250.0 - mean_b_flag).powi(2) + (300.0 - mean_b_flag).powi(2)) / 2.0).sqrt();
    let composed_expr = "(maxif(Response, Role == \"Trt\") OVER (PARTITION BY Batch) - minif(Response, Role == \"Trt\") OVER (PARTITION BY Batch)) + stdevif(Response, Flag == 1) OVER (PARTITION BY Batch)";
    assert_formula_rows(&s, None, composed_expr, &[(4, Num(150.0 + sd_b_flag))], 1e-10);
}

#[test]
fn r63_dag_tracks_partition_order_filter_and_frame_dependencies() {
    let ast = parse_formula("=mean(Val) FILTER (WHERE Active == 1) OVER (PARTITION BY [Grp], Info(\"Split\") ORDER BY [SortKey] DESC ROWS BETWEEN Info(\"W\") PRECEDING AND CURRENT ROW)").unwrap();
    let deps = extract_dependencies(&ast);
    for dep in [
        DependencyTarget::ColumnName(String::from("Val")),
        DependencyTarget::ColumnName(String::from("Active")),
        DependencyTarget::ColumnName(String::from("Grp")),
        DependencyTarget::ColumnName(String::from("SortKey")),
        DependencyTarget::InfoConstant(String::from("Split")),
        DependencyTarget::InfoConstant(String::from("W")),
    ] {
        assert!(deps.contains(&dep), "missing dep {dep:?} in {deps:?}");
    }

    let mut mv = mv_table(&[
        ("Running", &[empty(), empty(), empty(), empty()]),
        ("Raw", &[num(10.0), num(20.0), num(3.0), num(30.0)]),
        ("GrpCalc", &[empty(), empty(), empty(), empty()]),
        ("OrdCalc", &[empty(), empty(), empty(), empty()]),
        ("Keep", &[empty(), empty(), empty(), empty()]),
    ]);
    mv.variables[0].set_calculated_formula("=cumsum(Raw) WHERE Keep == 1 OVER (PARTITION BY GrpCalc ORDER BY OrdCalc ASC)");
    mv.variables[2].set_calculated_formula("=if($index < 2, \"G1\", \"G2\")");
    mv.variables[3].set_calculated_formula("=-$index");
    mv.variables[4].set_calculated_formula("=if(Raw > 5, 1, 0)");

    assert_eq!(evaluate_calculated_variables(&mut mv, None).unwrap().last().copied(), Some(0));
    assert_approx(mv.variables[0].cells[1].active_number().unwrap(), 20.0, 1e-12);
    assert_approx(mv.variables[0].cells[0].active_number().unwrap(), 30.0, 1e-12);
    assert!(mv.variables[0].cells[2].is_empty());
    assert_approx(mv.variables[0].cells[3].active_number().unwrap(), 30.0, 1e-12);

    for (col_idx, formula) in
        [(2, "=mean(Raw) OVER (PARTITION BY Running)"), (3, "=lag(Raw) OVER (ORDER BY Running)"), (4, "=sum(Raw) FILTER (WHERE Running > 0)")]
    {
        assert!(matches!(validate_no_formula_cycle(&mv, col_idx, formula), Err(TransformError::CircularDependency { .. })), "{formula}");
    }

    let mut s = sheet("cyc-self", TableArchetype::MultipleVariables(mv));
    as_mv_mut(&mut s).variables[0].set_calculated_formula("=mean(Raw) OVER (PARTITION BY Running)");
    assert!(matches!(evaluate_data_sheet_calculated_variables(&mut s, None), Err(TransformError::CircularDependency { .. })));
}

#[test]
fn r63_contextual_keywords_diagnostics_and_zero_row_safety() {
    let s = mv_sheet(
        "kw-mv",
        &[
            ("Order", &[num(3.0), num(2.0), num(1.0)]),
            ("Filter", &[num(1.0), num(1.0), num(0.0)]),
            ("Rows", &[num(10.0), num(20.0), num(30.0)]),
            ("Over", &[num(1.0), num(1.0), num(1.0)]),
        ],
    );
    assert_formula_rows(
        &s,
        None,
        "sum(Rows) WHERE Filter == 1 OVER (PARTITION BY Over ORDER BY Order ASC)",
        &[(2, Num(30.0)), (1, Num(30.0)), (0, Num(30.0))],
        1e-12,
    );
    assert_formula_rows(
        &s,
        None,
        "sum(Rows) WHERE Filter == 1 OVER (PARTITION BY Over ORDER BY Order DESC)",
        &[(0, Num(30.0)), (1, Num(30.0)), (2, Num(30.0))],
        1e-12,
    );
    assert_formula_rows(
        &s,
        None,
        "sum(Rows) WHERE Filter == 1 OVER (PARTITION BY Over ORDER BY Order ASC ROWS UNBOUNDED PRECEDING)",
        &[(2, Missing), (1, Num(20.0)), (0, Num(30.0))],
        1e-12,
    );
    assert_formula_rows(
        &s,
        None,
        "sum(Rows) WHERE Filter == 1 OVER (PARTITION BY Over ORDER BY Order DESC ROWS UNBOUNDED PRECEDING)",
        &[(0, Num(10.0)), (1, Num(30.0)), (2, Missing)],
        1e-12,
    );

    for bad_syntax in [
        "mean(Rows) OVER (PARTITION Over)",
        "mean(Rows) OVER (ORDER Order)",
        "mean(Rows) OVER (ROWS BETWEEN CURRENT ROW AND 1 PRECEDING)",
        "mean(Rows) OVER (ROWS BETWEEN UNBOUNDED FOLLOWING AND CURRENT ROW)",
        "mean(Rows) OVER (ROWS BETWEEN 1 PRECEDING AND 2 PRECEDING)",
        "mean(Rows) OVER (ROWS BETWEEN -1 PRECEDING AND CURRENT ROW)",
        "mean(Rows) OVER (ROWS 1 FOLLOWING)",
        "mean(Rows) OVER (PARTITION BY Over PARTITION BY Rows)",
        "mean(Rows) FILTER (WHERE Filter == 1) WHERE Filter == 1",
        "col(\"Rows\") OVER ()",
        "mean(Rows) OVER (",
    ] {
        assert!(parse_formula(bad_syntax).is_err(), "expected ParseError for `{bad_syntax}`");
    }

    for bad_eval in ["sin(Rows) OVER ()", "rank()"] {
        assert!(matches!(evaluate_formula_for_sheet(bad_eval, &s, None), Err(TransformError::InvalidSpec { .. })), "{bad_eval}");
    }

    let empty_s = sheet("empty", TableArchetype::MultipleVariables(MultipleVariablesTable::new(2, 0).unwrap()));
    for expr in ["lag(A, 1) OVER (PARTITION BY B ORDER BY A)", "mean(A) OVER (PARTITION BY B ROWS BETWEEN 1 PRECEDING AND 1 FOLLOWING)"] {
        assert!(evaluate_formula_for_sheet(expr, &empty_s, None).unwrap().is_empty(), "{expr}");
    }
}

#[test]
fn r63_select_and_transform_derived_columns_windowed_conditional_and_chained() {
    let (s, info) = build_assay_mv_sheet();
    let ctx = TransformContext { info_sheet: Some(&info), selected_data_sets: vec![2], ..Default::default() };

    // 1. Derived columns referencing non-selected source columns + projecting to XY.
    let spec = TransformAnalysisSpec::SelectAndTransform {
        filter_formula: Some(String::from("Flag == 1")),
        target_archetype: TableKind::Xy,
        derived_columns: vec![
            DerivedColumnFormula::new("FoldVsCtrl", "Response / mean(Response) FILTER (WHERE Role == \"Ctrl\") OVER (PARTITION BY Batch)"),
            DerivedColumnFormula::new("FoldZ", "zscore(FoldVsCtrl) OVER (PARTITION BY Batch)"),
        ],
        complete_rows_only: false,
        subject_column: None,
        row_title_column: None,
        contingency_count_column: None,
        include_variable_name_prefixes: false,
    };
    let out = execute_transform(&s, &spec, &ctx).unwrap();
    let xy = as_xy(&out.data_sheet);
    assert_eq!(
        (xy.x_title.as_str(), xy.data_sets.len(), xy.data_sets[0].title.as_str(), xy.data_sets[1].title.as_str(), xy.row_count()),
        ("Time", 2, "FoldVsCtrl", "FoldZ", 6)
    );

    // 2. filter_formula referencing a derived column.
    let spec_filter = TransformAnalysisSpec::SelectAndTransform {
        filter_formula: Some(String::from("abs(RespZ) <= 1.0")),
        target_archetype: TableKind::MultipleVariables,
        derived_columns: vec![DerivedColumnFormula::new("RespZ", "zscore(Response) OVER (PARTITION BY Batch)")],
        complete_rows_only: false,
        subject_column: None,
        row_title_column: None,
        contingency_count_column: None,
        include_variable_name_prefixes: false,
    };
    let mv_out = execute_transform(&s, &spec_filter, &TransformContext::default()).unwrap();
    let out_mv = as_mv(&mv_out.data_sheet);
    assert_eq!(out_mv.variables.len(), 7);
    assert!(out_mv.row_count() < 8);
    assert!((0..out_mv.row_count()).all(|r| out_mv.variables[6].cells[r].active_number().unwrap().abs() <= 1.0));

    // 3. In-place column transform on XY source table.
    let mut xy_s = xy_single("xy-src", &[1.0, 2.0, 3.0, 4.0], &[&[10.0, 20.0, 30.0, 40.0]]);
    if let TableArchetype::Xy(t) = &mut xy_s.archetype {
        t.x_title = String::from("Time");
        t.data_sets[0].title = String::from("Signal");
    }
    let xy_derived = execute_select_with_derived(
        &xy_s,
        &[],
        &[DerivedColumnFormula::new("Signal", "Signal - minif(Signal, X > 1)")],
        TableKind::Xy,
        &TransformContext::default(),
    )
    .unwrap();
    let xy_after = as_xy(&xy_derived.data_sheet);
    assert_eq!(xy_after.data_sets.len(), 1);
    for (r, exp) in [(0, -10.0), (1, 0.0), (3, 20.0)] {
        assert_approx(xy_after.data_sets[0].cells[r][0].active_number().unwrap(), exp, 1e-12);
    }
}

#[test]
fn audit_14_conditional_aggregates_canonical_arg_order_with_boolean_values() {
    // Regression for Audit #14: canonical `(values, condition)` order even when `values` is 0/1 and `condition` has values > 1.
    let s = mv_sheet("audit14-mv", &[("Reading", &[num(1.0), num(1.0), num(0.0)]), ("Flag", &[num(2.0), num(0.0), num(2.0)])]);
    for (expr, expected) in [
        ("sumif(Reading, Flag)", 1.0),
        ("sumif(Reading, Flag != 0)", 1.0),
        ("countif(Reading, Flag)", 2.0),
        ("countif(Reading, Flag != 0)", 2.0),
        ("countaif(Reading, Flag)", 2.0),
        ("countaif(Reading, Flag != 0)", 2.0),
        ("meanif(Reading, Flag)", 0.5),
        ("meanif(Reading, Flag != 0)", 0.5),
        ("minif(Reading, Flag)", 0.0),
        ("minif(Reading, Flag != 0)", 0.0),
        ("maxif(Reading, Flag)", 1.0),
        ("maxif(Reading, Flag != 0)", 1.0),
        ("stdevif(Reading, Flag)", 0.5_f64.sqrt()),
        ("sdif(Reading, Flag != 0)", 0.5_f64.sqrt()),
        ("stderrif(Reading, Flag)", 0.5),
        ("semif(Reading, Flag != 0)", 0.5),
        ("sumif(Flag, Reading)", 2.0),
        ("sumif(Flag != 0, Reading)", 1.0),
    ] {
        assert_formula_first(&s, None, expr, Num(expected), 1e-12);
    }
}

#[test]
fn r1_s04_02_long_left_assoc_chain_evaluates_without_stack_overflow() {
    let expr_text = vec!["1"; 8_000].join("+");
    let handle = std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(move || {
            let s = col_nums("s-chain", &[("A", &[42.0])]);
            drop(parse_formula(&expr_text).unwrap());
            evaluate_formula_for_sheet(&expr_text, &s, None).unwrap()[0].as_finite_f64().unwrap()
        })
        .unwrap();
    assert_approx(handle.join().expect("2 MiB worker thread must not stack overflow"), 8_000.0, 1e-12);
}

#[test]
fn r1_s04_04_builtin_constants_not_shadowed_by_column_letters() {
    let s = col_nums("s-const", &[("Series0", &[100.0]), ("Series1", &[101.0]), ("Series2", &[102.0]), ("Series3", &[103.0]), ("Series4", &[104.0])]);
    let e_sq = std::f64::consts::E * std::f64::consts::E;

    // Bare `e`/`pi` resolve to math constants while explicit `[E]` reads column index 4 (104.0).
    for (expr, expected) in [("exp(1) * e", e_sq), ("pi", std::f64::consts::PI), ("[E]", 104.0)] {
        assert_formula_first(&s, None, expr, Num(expected), 1e-12);
    }

    // Calculated variable at index 4 (`E`) using `=exp(1) * e` must neither falsely self-cycle nor read col 4.
    let mut mv = MultipleVariablesTable::new(5, 2).unwrap();
    for i in 0..5 {
        mv.variables[i].title = if i == 4 { String::from("E") } else { format!("V{i}") };
        mv.variables[i].cells = vec![num(99.0), num(99.0)];
    }
    validate_no_formula_cycle(&mv, 4, "=exp(1) * e").unwrap();
    assert!(matches!(validate_no_formula_cycle(&mv, 4, "=[E] + 1"), Err(TransformError::CircularDependency { .. })));

    mv.variables[4].set_calculated_formula("=exp(1) * e");
    evaluate_calculated_variables(&mut mv, None).unwrap();
    assert_approx(mv.variables[4].cells[0].active_number().unwrap(), e_sq, 1e-12);
}

#[test]
fn r1_s04_13_non_ascii_unexpected_char_reports_exact_span() {
    let cases = [
        ("[A]\u{a0}+ 1", 3_usize, '\u{a0}'),
        ("[A] + €", 6_usize, '€'),
        ("  = [A] + €   ", 10_usize, '€'),
        ("  = [A]\u{a0}+ 1  ", 7_usize, '\u{a0}'),
        ("x × y", 2_usize, '×'),
        ("² + 1", 0_usize, '²'),
        ("1 − 2", 2_usize, '−'),
        ("1 +\u{200b} 2", 3_usize, '\u{200b}'),
        ("😀", 0_usize, '😀'),
    ];
    for (formula, expected_pos, expected_ch) in cases {
        let TransformError::ParseError { position, message } = parse_formula(formula).unwrap_err() else {
            panic!("expected ParseError for `{formula}`");
        };
        assert!(!message.contains("token limit"), "unexpected token-limit error for `{formula}`: {message}");
        assert!(message.contains("unexpected character") && message.contains(expected_ch), "bad message `{message}` for `{formula}`");
        assert_eq!(position, expected_pos, "wrong byte span for `{formula}`");
        assert!(formula.get(position..).is_some_and(|tail| tail.starts_with(expected_ch)), "span {position} mismatch in `{formula}`");
    }

    let dollar_err = parse_formula("  = $€  ").unwrap_err();
    assert!(matches!(dollar_err, TransformError::ParseError { position: 4, ref message } if message.contains("expected variable name")));
}

#[test]
fn r1_s04_13_valid_unicode_identifiers_and_r1_s04_02_drop_remain_intact() {
    for valid in ["α + β * µM", "[Price (€)] * 1.2"] {
        assert!(parse_formula(valid).is_ok(), "expected valid formula `{valid}`");
    }
    let chain = vec!["1"; 8_000].join("+");
    std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(move || drop(parse_formula(&chain).unwrap()))
        .unwrap()
        .join()
        .expect("R1-S04-02 iterative Drop must not overflow 2 MiB stack");
}

#[test]
fn fa_sec03_13_countif_string_true_and_scalar_const_arg_guards() {
    let s = mv_sheet(
        "mv-f13",
        &[
            ("FlagText", &[txt("true"), txt("false"), txt("true"), txt("yes")]),
            ("Y", &[num(10.0), num(20.0), num(30.0), num(40.0)]),
            ("Step", &[num(1.0), num(2.0), num(1.0), num(1.0)]),
        ],
    );
    assert_formula_rows(&s, None, "countif(FlagText, \"true\")", &[(0, Num(2.0))], 1e-12);

    for bad in ["lag(Y, Step)", "lag(Y, [Step])", "lag(Y, $row)", "quantile(Y, row_number())", "rolling_mean(Y, lag(Y, 1))"] {
        assert!(matches!(evaluate_formula_for_sheet(bad, &s, None), Err(TransformError::InvalidSpec { .. })), "`{bad}` must fail with InvalidSpec");
    }

    let info = info_with_numbers("info-f13", &[("W", 1.0)]);
    let win_expr = "mean(Y) OVER (ORDER BY $index ROWS BETWEEN Info(\"W\") PRECEDING AND CURRENT ROW)";
    assert_formula_rows(&s, Some(&info), win_expr, &[(1, Num(15.0))], 1e-12);

    let mut empty_mv = MultipleVariablesTable::new(1, 0).unwrap();
    empty_mv.variables[0].title = String::from("Y");
    assert!(evaluate_formula_for_sheet(win_expr, &sheet("mv-f13-0", TableArchetype::MultipleVariables(empty_mv)), Some(&info)).unwrap().is_empty());
}

#[test]
fn rv_55_column_e_and_named_constants_resolve_and_recalculate_in_dag() {
    let mut mv = mv_table(&[
        ("A", &[empty(), empty(), empty()]),
        ("B", &[num(1.0), num(2.0), num(3.0)]),
        ("C", &[empty(), empty(), empty()]),
        ("D", &[empty(), empty(), empty()]),
        ("E", &[num(10.0), num(20.0), num(30.0)]),
    ]);

    assert_eq!(extract_dependencies(&parse_formula("=E*2").unwrap()), vec![DependencyTarget::ColumnName(String::from("E"))]);
    assert!(matches!(validate_no_formula_cycle(&mv, 4, "=E + 1"), Err(TransformError::CircularDependency { .. })));
    validate_no_formula_cycle(&mv, 0, "=E*2").unwrap();
    mv.variables[0].set_calculated_formula("=E*2");

    let mut s = sheet("rv55-mv", TableArchetype::MultipleVariables(mv));
    evaluate_data_sheet_calculated_variables(&mut s, None).unwrap();
    for (r, exp) in [20.0, 40.0, 60.0].into_iter().enumerate() {
        assert_approx(as_mv(&s).variables[0].cells[r].active_number().unwrap(), exp, 1e-12);
    }

    // Mutate column E and verify recalculation updates column A.
    as_mv_mut(&mut s).variables[4].cells = vec![num(7.5), num(12.5), num(25.0)];
    evaluate_data_sheet_calculated_variables(&mut s, None).unwrap();
    for (r, exp) in [15.0, 25.0, 50.0].into_iter().enumerate() {
        assert_approx(as_mv(&s).variables[0].cells[r].active_number().unwrap(), exp, 1e-12);
    }

    // Topological ordering when E (index 4) is calculated (`=B + 100`) and A (index 0) is `=E * 2`.
    let t = as_mv_mut(&mut s);
    t.variables[4].set_calculated_formula("=B + 100");
    assert_eq!(evaluate_calculated_variables(t, None).unwrap(), vec![4, 0]);
    assert_approx(t.variables[0].cells[0].active_number().unwrap(), 202.0, 1e-12);
    assert_approx(t.variables[0].cells[2].active_number().unwrap(), 206.0, 1e-12);

    // Explicit columns named `e`, `pi`, `tau` resolve before built-in constants and track deps.
    let mut named_mv =
        mv_table(&[("Out", &[empty(), empty()]), ("e", &[num(10.0), num(20.0)]), ("pi", &[num(3.0), num(4.0)]), ("tau", &[num(1.0), num(2.0)])]);
    named_mv.variables[0].set_calculated_formula("=e + pi + tau");
    assert!(matches!(validate_no_formula_cycle(&named_mv, 2, "=pi + 1"), Err(TransformError::CircularDependency { .. })));
    assert_eq!(evaluate_calculated_variables(&mut named_mv, None).unwrap(), vec![0]);
    assert_approx(named_mv.variables[0].cells[0].active_number().unwrap(), 14.0, 1e-12);
    assert_approx(named_mv.variables[0].cells[1].active_number().unwrap(), 26.0, 1e-12);

    // Without matching columns, built-in constants resolve cleanly.
    let small = col_empty("rv55-small", 3, 1);
    let expected_const = std::f64::consts::E + std::f64::consts::PI + std::f64::consts::TAU + 1.0;
    assert_formula_first(&small, None, "=e + pi + tau + true + false", Num(expected_const), 1e-12);
}

#[test]
fn rv_58_word_not_binds_looser_than_comparisons_and_tighter_than_and_or() {
    let ast_gt = parse_formula("not Dose > 5").unwrap();
    assert!(matches!(ast_gt, Expr::Unary { op: UnaryOp::Not, expr: ref inner } if matches!(inner.as_ref(), Expr::Binary { op: BinaryOp::Gt, .. })));

    let ast_and = parse_formula("not A == 1 and B == 2").unwrap();
    let Expr::Binary { op: BinaryOp::And, left, right } = &ast_and else {
        panic!("expected `(not (A == 1)) and (B == 2)`, got {ast_and:?}");
    };
    assert!(matches!(left.as_ref(), Expr::Unary { op: UnaryOp::Not, expr } if matches!(expr.as_ref(), Expr::Binary { op: BinaryOp::Eq, .. })));
    assert!(matches!(right.as_ref(), Expr::Binary { op: BinaryOp::Eq, .. }));

    assert_eq!(eval_scalar_expr(&ast_and, &ScalarEnv::new(vec![("A", 2.0), ("B", 2.0)], None)).unwrap().as_finite_f64(), Some(1.0));
    assert_eq!(eval_scalar_expr(&ast_and, &ScalarEnv::new(vec![("A", 1.0), ("B", 2.0)], None)).unwrap().as_finite_f64(), Some(0.0));

    let s = mv_sheet("rv58-sel", &[("Dose", &[num(0.0), num(3.0), num(5.0), num(10.0)])]);
    let filtered =
        execute_select(&s, &[SelectRule::Predicate(String::from("not Dose > 5"))], TableKind::MultipleVariables, &TransformContext::default())
            .unwrap();
    let kept: Vec<f64> = as_mv(&filtered.data_sheet).variables[0].cells.iter().filter_map(Cell::active_number).collect();
    assert_eq!(kept, vec![0.0, 3.0, 5.0]);

    // Symbolic `!` keeps high unary precedence (`!0 == 1` -> `(!0) == 1` -> 1.0).
    assert_eq!(eval_scalar_expr(&parse_formula("!0 == 1").unwrap(), &ScalarEnv::default()).unwrap().as_finite_f64(), Some(1.0));
}

#[test]
fn rv_62_exclude_row_predicate_handles_blank_text_and_excluded_cells_while_rejecting_unknown_columns() {
    let csv = "10,50\n20,\n30,150\n40,N/A\n50,*250\n60";
    let mut target = mv_empty("rv62-dst", 2, 1);
    let spec = clipboard_spec(
        PlacementMode::Overwrite,
        CellCoord::new(0, 0, 0),
        ImportFilterSpec { parse_asterisk_exclusions: true, ..ImportFilterSpec::default() },
    );
    let opts = ImportPipelineOptions { exclude_row_predicate: Some(String::from("B>100")), ..ImportPipelineOptions::default() };

    let report = apply_import_link_pipeline(
        &mut target,
        &spec,
        ImportSourcePayload::DelimitedText { text: csv, delimiter: ',', decimal_separator: '.' },
        &opts,
        None,
    )
    .unwrap();
    assert_eq!(report.rows_placed, 6);

    let mv = as_mv(&target);
    let excl_pairs: Vec<(bool, bool)> = (0..6).map(|r| (mv.variables[0].cells[r].excluded, mv.variables[1].cells[r].excluded)).collect();
    assert_eq!(excl_pairs, vec![(false, false), (false, false), (true, true), (false, false), (false, true), (false, false)]);
    assert!(mv.variables[1].cells[1].is_empty());

    // Genuinely unknown column names still return UnknownVariable.
    let bad_opts = ImportPipelineOptions { exclude_row_predicate: Some(String::from("NoSuchCol > 100")), ..ImportPipelineOptions::default() };
    let mut target2 = mv_empty("rv62-bad", 2, 1);
    let err = apply_import_link_pipeline(
        &mut target2,
        &spec,
        ImportSourcePayload::DelimitedText { text: "10,50\n20,150", delimiter: ',', decimal_separator: '.' },
        &bad_opts,
        None,
    )
    .unwrap_err();
    assert!(matches!(err, TransformError::UnknownVariable { ref name } if name == "NoSuchCol"), "unexpected error: {err:?}");
}

#[test]
fn rv_64_kleene_three_valued_logic_minmax_missing_and_internal_result_short_row_padding() {
    let s = mv_sheet(
        "rv64-mv",
        &[
            ("A", &[num(10.0), num(2.0), num(2.0), empty()]),
            ("B", &[empty(), empty(), num(20.0), empty()]),
            ("C", &[num(4.0), excl(99.0), num(8.0), empty()]),
        ],
    );
    let (m, n) = (FormulaValue::Missing, FormulaValue::Number);
    for (expr, expected) in [
        ("=A > 5 or B > 5", vec![n(1.0), m.clone(), n(1.0), m.clone()]),
        ("=or(B > 5, A > 5)", vec![n(1.0), m.clone(), n(1.0), m.clone()]),
        ("=A > 5 and B > 5", vec![m.clone(), n(0.0), n(0.0), m.clone()]),
        ("=and(B > 5, A > 5)", vec![m.clone(), n(0.0), n(0.0), m.clone()]),
        ("=min(A, B, C)", vec![n(4.0), n(2.0), n(2.0), m.clone()]),
        ("=max(A, B, C)", vec![n(10.0), n(2.0), n(20.0), m]),
    ] {
        assert_eq!(evaluate_formula_for_sheet(expr, &s, None).unwrap(), expected, "{expr}");
    }

    // Internal-result import pads empty/short rows instead of skipping them and shifting later rows up.
    let rc = |value: f64| ResultCell::Number { value, prefix: None, units: None };
    let res_sheet = result_sheet_with_tab(
        "res-rv64",
        ResultTab {
            id: String::from("summary"),
            title: String::from("Summary"),
            kind: ResultTabKind::MainSummary,
            column_headers: str_vec(&["Stat", "Val"]),
            row_labels: str_vec(&["R0", "Sep", "Short", "R3"]),
            rows: vec![vec![rc(1.0), rc(2.0)], vec![], vec![rc(10.0)], vec![rc(30.0), rc(40.0)]],
            footnotes: Vec::new(),
        },
    );
    let mut dst = mv_empty("rv64-res-dst", 2, 1);
    let link_spec = ImportLinkSpec {
        source: LinkSource::InternalSheet {
            sheet_id: SheetId::new("res-rv64"),
            kind: InternalLinkKind::TerminalResultSheet,
            tab_id: Some(String::from("summary")),
            range: SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(3, 1, 0)),
        },
        filter: ImportFilterSpec::default(),
        placement: ImportPlacementSpec::default(),
    };
    let rep =
        apply_import_link_pipeline(&mut dst, &link_spec, ImportSourcePayload::InternalResult(&res_sheet), &ImportPipelineOptions::default(), None)
            .unwrap();
    assert_eq!((rep.rows_placed, rep.cols_placed), (4, 2));
    let dst_mv = as_mv(&dst);
    let grid: Vec<(Option<f64>, Option<f64>)> =
        (0..4).map(|r| (dst_mv.variables[0].cells[r].active_number(), dst_mv.variables[1].cells[r].active_number())).collect();
    assert_eq!(grid, vec![(Some(1.0), Some(2.0)), (None, None), (Some(10.0), None), (Some(30.0), Some(40.0))]);
}

#[test]
fn cb076_cb077_cb134_formula_lazy_if_lag_default_case_insensitive_rank_and_type6_quantiles() {
    // CB-076: lazy `if` does not evaluate the untaken branch or advance its RNG stream, and `lag`/`lead` honor default.
    let s = mv_sheet(
        "mv-cb",
        &[
            ("G", &[txt("x"), txt("X"), txt("y"), txt("y"), txt("x"), txt("y")]),
            ("A", &[num(10.0), num(20.0), num(30.0), num(40.0), num(50.0), num(60.0)]),
            ("V", &[num(3.0), num(-7.0), num(2.5), num(2.5), num(10.0), num(0.5)]),
        ],
    );
    assert_formula_rows(&s, None, "if(1 == 1, 5, col(99))", &[(0, Num(5.0)), (5, Num(5.0))], 1e-12);
    assert_formula_rows(&s, None, "if(1 == 0, Missing_Col, 7)", &[(0, Num(7.0)), (5, Num(7.0))], 1e-12);
    let with_if = evaluate_formula_for_sheet("if(1 == 1, 1, gauss(0, 1)) + gauss(0, 1)", &s, None).unwrap();
    let baseline = evaluate_formula_for_sheet("1 + gauss(0, 1)", &s, None).unwrap();
    assert_eq!(with_if, baseline);
    assert_formula_rows(&s, None, "lag(A, 1, 0)", &[(0, Num(0.0)), (1, Num(10.0)), (5, Num(50.0))], 1e-12);
    assert_formula_rows(&s, None, "lead(A, 1, -1)", &[(0, Num(20.0)), (4, Num(60.0)), (5, Num(-1.0))], 1e-12);

    // CB-077: case-insensitive text `rank` ties `x` and `X` at average rank 2.0.
    assert_formula_rows(
        &s,
        None,
        "rank(G)",
        &[(0, Num(2.0)), (1, Num(2.0)), (2, Num(5.0)), (3, Num(5.0)), (4, Num(2.0)), (5, Num(5.0))],
        1e-12,
    );

    // CB-134: `iqr`, `percentile`, and `quantile` default to Hyndman-Fan Type 6 matching descriptive stats, with opt-in 7.
    let probe = mv_sheet("mv-cb134", &[("V", &[num(3.0), num(-7.0), num(2.5), num(2.5), num(10.0), num(0.5), num(-1.5), num(4.0)])]);
    assert_formula_rows(&probe, None, "iqr(V)", &[(0, Num(4.75))], 1e-12);
    assert_formula_rows(&probe, None, "percentile(V, 25)", &[(0, Num(-1.0))], 1e-12);
    assert_formula_rows(&probe, None, "quantile(V, 0.25)", &[(0, Num(-1.0))], 1e-12);
    assert_formula_rows(&probe, None, "percentile(V, 75)", &[(0, Num(3.75))], 1e-12);
    assert_formula_rows(&probe, None, "iqr(V, 7)", &[(0, Num(3.25))], 1e-12);
    assert_formula_rows(&probe, None, "quantile(V, 0.25, 7)", &[(0, Num(0.0))], 1e-12);
}
