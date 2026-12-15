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
        roles: None,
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
        roles: None,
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
        mv.variables[i].cells = vec![num(99.0), num(99.0)].into();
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
    as_mv_mut(&mut s).variables[4].cells = vec![num(7.5), num(12.5), num(25.0)].into();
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
    assert_formula_rows(&s, None, "rank(G)", &[(0, Num(2.0)), (1, Num(2.0)), (2, Num(5.0)), (3, Num(5.0)), (4, Num(2.0)), (5, Num(5.0))], 1e-12);

    // CB-134: `iqr`, `percentile`, and `quantile` default to Hyndman-Fan Type 6 matching descriptive stats, with opt-in 7.
    let probe = mv_sheet("mv-cb134", &[("V", &[num(3.0), num(-7.0), num(2.5), num(2.5), num(10.0), num(0.5), num(-1.5), num(4.0)])]);
    assert_formula_rows(&probe, None, "iqr(V)", &[(0, Num(4.75))], 1e-12);
    assert_formula_rows(&probe, None, "percentile(V, 25)", &[(0, Num(-1.0))], 1e-12);
    assert_formula_rows(&probe, None, "quantile(V, 0.25)", &[(0, Num(-1.0))], 1e-12);
    assert_formula_rows(&probe, None, "percentile(V, 75)", &[(0, Num(3.75))], 1e-12);
    assert_formula_rows(&probe, None, "iqr(V, 7)", &[(0, Num(3.25))], 1e-12);
    assert_formula_rows(&probe, None, "quantile(V, 0.25, 7)", &[(0, Num(0.0))], 1e-12);
}

#[test]
fn formula_work_budget_rejects_repeated_ref_before_column_materialization() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use curvebook_transform::{FormulaContext, MAX_FORMULA_ROW_OPS, TransformError, estimate_formula_row_ops, eval_column_expr, parse_formula};

    struct CountingLargeContext {
        rows: usize,
        col_calls: AtomicUsize,
    }

    impl FormulaContext for CountingLargeContext {
        fn row_count(&self) -> usize {
            self.rows
        }

        fn resolve_column_index(&self, name: &str) -> Option<usize> {
            name.eq_ignore_ascii_case("A").then_some(0)
        }

        fn column_count(&self) -> usize {
            1
        }

        fn column_values(&self, _col_idx: usize) -> Option<Vec<FormulaValue>> {
            self.col_calls.fetch_add(1, Ordering::Relaxed);
            Some(vec![FormulaValue::Number(1.0); self.rows])
        }

        fn resolve_info_constant(&self, _name: &str) -> Option<FormulaValue> {
            None
        }
    }

    // 4,000 repeated references (`A + A + ...`) against 1,000,000 rows => ~7.999B estimated ops.
    let repeated = vec!["A"; 4_000].join(" + ");
    let expr = parse_formula(&repeated).unwrap();
    let rows = 1_000_000;
    let estimated = estimate_formula_row_ops(&expr, rows);
    assert!(estimated > MAX_FORMULA_ROW_OPS, "estimated={estimated}, limit={MAX_FORMULA_ROW_OPS}");

    let ctx = CountingLargeContext { rows, col_calls: AtomicUsize::new(0) };
    let err = eval_column_expr(&expr, &ctx).expect_err("oversized repeated-ref formula must be rejected before allocation");
    assert_eq!(err, TransformError::FormulaWorkLimitExceeded { ops: estimated, limit: MAX_FORMULA_ROW_OPS });
    assert_eq!(ctx.col_calls.load(Ordering::Relaxed), 0, "column_values must not be called when static work budget fails");
}

#[test]
fn formula_repeated_references_materialize_source_columns_at_most_once() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use curvebook_transform::{FormulaContext, eval_column_expr, parse_formula};

    struct CountingTableContext {
        cols: Vec<Vec<FormulaValue>>,
        calls: Vec<AtomicUsize>,
    }

    impl CountingTableContext {
        fn new(cols: Vec<Vec<FormulaValue>>) -> Self {
            let calls = (0..cols.len()).map(|_| AtomicUsize::new(0)).collect();
            Self { cols, calls }
        }

        fn call_count(&self, idx: usize) -> usize {
            self.calls[idx].load(Ordering::Relaxed)
        }
    }

    impl FormulaContext for CountingTableContext {
        fn row_count(&self) -> usize {
            self.cols.first().map_or(0, Vec::len)
        }

        fn resolve_column_index(&self, name: &str) -> Option<usize> {
            if name.eq_ignore_ascii_case("A") {
                Some(0)
            } else if name.eq_ignore_ascii_case("B") {
                Some(1)
            } else {
                None
            }
        }

        fn column_count(&self) -> usize {
            self.cols.len()
        }

        fn column_values(&self, col_idx: usize) -> Option<Vec<FormulaValue>> {
            self.calls.get(col_idx)?.fetch_add(1, Ordering::Relaxed);
            self.cols.get(col_idx).cloned()
        }

        fn resolve_info_constant(&self, _name: &str) -> Option<FormulaValue> {
            None
        }
    }

    let a_vals = vec![FormulaValue::Number(1.5), FormulaValue::Number(-2.0), FormulaValue::Number(4.0), FormulaValue::Missing];
    let b_vals = vec![FormulaValue::Number(10.0), FormulaValue::Number(3.0), FormulaValue::Number(0.5), FormulaValue::Number(7.0)];

    // Repeated single-column reference: A + A + A + A + A
    let ctx1 = CountingTableContext::new(vec![a_vals.clone(), b_vals.clone()]);
    let expr1 = parse_formula("A + A + A + A + A").unwrap();
    let out1 = eval_column_expr(&expr1, &ctx1).unwrap();
    assert_eq!(out1, vec![FormulaValue::Number(7.5), FormulaValue::Number(-10.0), FormulaValue::Number(20.0), FormulaValue::Missing]);
    assert_eq!(ctx1.call_count(0), 1, "column A must be materialized exactly once");
    assert_eq!(ctx1.call_count(1), 0, "unreferenced column B must not be materialized");

    // Mixed repeated references across binary, unary, and call nodes: A + B + A * B + (-A) + abs(B)
    let ctx2 = CountingTableContext::new(vec![a_vals, b_vals]);
    let expr2 = parse_formula("A + B + A * B + (-A) + abs(B)").unwrap();
    let out2 = eval_column_expr(&expr2, &ctx2).unwrap();
    // Simplifies to 2*B + A*B when A and B are finite (since B > 0), Missing when A is Missing.
    assert_eq!(out2, vec![FormulaValue::Number(35.0), FormulaValue::Number(0.0), FormulaValue::Number(3.0), FormulaValue::Missing]);
    assert_eq!(ctx2.call_count(0), 1, "column A must be materialized exactly once across mixed expressions");
    assert_eq!(ctx2.call_count(1), 1, "column B must be materialized exactly once across mixed expressions");
}

#[test]
fn formula_cancellable_eval_polls_cancellation_inside_row_loops() {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use curvebook_transform::{
        FORMULA_CANCEL_CHECK_INTERVAL, FormulaContext, TransformError, eval_column_expr_cancellable,
        evaluate_data_sheet_calculated_variables_cancellable, parse_formula,
    };

    // 1. Pre-cancelled flag rejects immediately without reading any columns.
    struct CancelOnReadContext<'a> {
        rows: usize,
        cancel_after_read: bool,
        cancelled: &'a AtomicBool,
        reads: AtomicUsize,
    }

    impl FormulaContext for CancelOnReadContext<'_> {
        fn row_count(&self) -> usize {
            self.rows
        }

        fn resolve_column_index(&self, name: &str) -> Option<usize> {
            name.eq_ignore_ascii_case("A").then_some(0)
        }

        fn column_count(&self) -> usize {
            1
        }

        fn column_values(&self, _col_idx: usize) -> Option<Vec<FormulaValue>> {
            self.reads.fetch_add(1, Ordering::Relaxed);
            if self.cancel_after_read {
                self.cancelled.store(true, Ordering::Relaxed);
            }
            Some(vec![FormulaValue::Number(2.0); self.rows])
        }

        fn resolve_info_constant(&self, _name: &str) -> Option<FormulaValue> {
            None
        }
    }

    let expr = parse_formula("sin(A) + A * 3.0 + (-A)").unwrap();
    let pre_cancelled = AtomicBool::new(true);
    let ctx_pre = CancelOnReadContext {
        rows: FORMULA_CANCEL_CHECK_INTERVAL * 4,
        cancel_after_read: false,
        cancelled: &pre_cancelled,
        reads: AtomicUsize::new(0),
    };
    assert_eq!(eval_column_expr_cancellable(&expr, &ctx_pre, Some(&pre_cancelled)), Err(TransformError::Cancelled));
    assert_eq!(ctx_pre.reads.load(Ordering::Relaxed), 0);

    // 2. Cancellation triggered mid-evaluation (after column read, before/inside row loops) aborts promptly.
    let mid_cancelled = AtomicBool::new(false);
    let ctx_mid = CancelOnReadContext {
        rows: FORMULA_CANCEL_CHECK_INTERVAL * 4,
        cancel_after_read: true,
        cancelled: &mid_cancelled,
        reads: AtomicUsize::new(0),
    };
    assert_eq!(eval_column_expr_cancellable(&expr, &ctx_mid, Some(&mid_cancelled)), Err(TransformError::Cancelled));
    assert_eq!(ctx_mid.reads.load(Ordering::Relaxed), 1);

    // 3. DataSheet-level cancellable DAG helper honors cancellation without mutating cells.
    let mut sheet = mv_sheet("mv-cancel", &[("A", &[num(1.0), num(2.0), num(3.0)]), ("B", &[num(99.0), num(99.0), num(99.0)])]);
    if let TableArchetype::MultipleVariables(mv) = &mut sheet.archetype {
        mv.variables[1].set_calculated_formula("=A * 10");
    }
    assert_eq!(evaluate_data_sheet_calculated_variables_cancellable(&mut sheet, None, Some(&pre_cancelled)), Err(TransformError::Cancelled));
    assert_eq!(as_mv(&sheet).variables[1].cells[0].active_number(), Some(99.0), "cancelled evaluation must leave cells untouched");
}

#[test]
fn window_order_by_reuses_shared_text_column_without_deep_clones() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use curvebook_transform::{FormulaContext, eval_column_expr, parse_formula};

    struct SharedTextWindowContext {
        texts: Vec<FormulaValue>,
        nums: Vec<FormulaValue>,
        text_calls: AtomicUsize,
        num_calls: AtomicUsize,
    }

    impl FormulaContext for SharedTextWindowContext {
        fn row_count(&self) -> usize {
            self.texts.len()
        }

        fn resolve_column_index(&self, name: &str) -> Option<usize> {
            if name.eq_ignore_ascii_case("S") {
                Some(0)
            } else if name.eq_ignore_ascii_case("V") {
                Some(1)
            } else {
                None
            }
        }

        fn column_count(&self) -> usize {
            2
        }

        fn column_values(&self, col_idx: usize) -> Option<Vec<FormulaValue>> {
            match col_idx {
                0 => {
                    self.text_calls.fetch_add(1, Ordering::Relaxed);
                    Some(self.texts.clone())
                }
                1 => {
                    self.num_calls.fetch_add(1, Ordering::Relaxed);
                    Some(self.nums.clone())
                }
                _ => None,
            }
        }

        fn resolve_info_constant(&self, _name: &str) -> Option<FormulaValue> {
            None
        }
    }

    // 2,048 rows * 4 KiB per string = ~8 MiB for column `S`.
    // Referencing `S` across `PARTITION BY S` and 32 `ORDER BY` keys would allocate ~264 MiB (> 64 MiB cap)
    // if deep-cloned per key, but `Rc` sharing retains the single buffer once.
    let rows = 2_048_usize;
    let payload_a = format!("grp-a-{}", "x".repeat(4_090));
    let payload_b = format!("grp-b-{}", "y".repeat(4_090));
    let texts: Vec<FormulaValue> = (0..rows).map(|r| FormulaValue::Text(if r % 2 == 0 { payload_a.clone() } else { payload_b.clone() })).collect();
    let nums: Vec<FormulaValue> = (0..rows).map(|r| FormulaValue::Number((rows - r) as f64)).collect();
    let ctx = SharedTextWindowContext { texts, nums, text_calls: AtomicUsize::new(0), num_calls: AtomicUsize::new(0) };

    let mut order_keys = vec!["S"; 32];
    order_keys.push("V ASC");
    let formula = format!("row_number() OVER (PARTITION BY S ORDER BY {})", order_keys.join(", "));
    let expr = parse_formula(&formula).unwrap();
    let out = eval_column_expr(&expr, &ctx).unwrap();

    assert_eq!(ctx.text_calls.load(Ordering::Relaxed), 1, "shared text column `S` must be materialized only once");
    assert_eq!(ctx.num_calls.load(Ordering::Relaxed), 1, "tie-breaker column `V` must be materialized only once");
    assert_eq!(out.len(), rows);
    // Even rows (0, 2, ..., 2046) form partition A of size 1024 sorted by descending `r` (ascending `rows - r`):
    // row 2046 has smallest `V` (2.0) -> row_number 1, row 0 has largest `V` (2048.0) -> row_number 1024.
    assert_eq!(out[2_046], FormulaValue::Number(1.0));
    assert_eq!(out[0], FormulaValue::Number(1_024.0));
    // Odd rows (1, 3, ..., 2047) form partition B of size 1024: row 2047 -> 1, row 1 -> 1024.
    assert_eq!(out[2_047], FormulaValue::Number(1.0));
    assert_eq!(out[1], FormulaValue::Number(1_024.0));
}

#[test]
fn window_order_by_distinct_computed_text_keys_enforce_key_memory_budget() {
    use curvebook_transform::{FormulaContext, MAX_FORMULA_ROW_OPS, TransformError, estimate_formula_row_ops, eval_column_expr, parse_formula};

    struct BaseTextContext {
        col: Vec<FormulaValue>,
    }

    impl FormulaContext for BaseTextContext {
        fn row_count(&self) -> usize {
            self.col.len()
        }

        fn resolve_column_index(&self, name: &str) -> Option<usize> {
            name.eq_ignore_ascii_case("S").then_some(0)
        }

        fn column_count(&self) -> usize {
            1
        }

        fn column_values(&self, col_idx: usize) -> Option<Vec<FormulaValue>> {
            (col_idx == 0).then(|| self.col.clone())
        }

        fn resolve_info_constant(&self, _name: &str) -> Option<FormulaValue> {
            None
        }
    }

    // 4,096 rows * 4,096 bytes = 16 MiB per computed column (well under 64 MiB single-column concat cap).
    let rows = 4_096_usize;
    let base = "z".repeat(4_096);
    let ctx = BaseTextContext { col: vec![FormulaValue::Text(base); rows] };

    // 3 distinct computed keys (~48.4 MiB) fit within `MAX_WINDOW_KEY_BYTES` (64 MiB).
    let ok_expr = parse_formula("row_number() OVER (ORDER BY concat(S, \"a\"), concat(S, \"b\"), concat(S, \"c\"))").unwrap();
    assert!(estimate_formula_row_ops(&ok_expr, rows) < MAX_FORMULA_ROW_OPS);
    assert_eq!(eval_column_expr(&ok_expr, &ctx).unwrap().len(), rows);

    // 5 distinct computed keys (~80.6 MiB > 64 MiB, while total ops ~291k << 50M) must fail with `InvalidSpec`.
    let over_expr =
        parse_formula("row_number() OVER (ORDER BY concat(S, \"a\"), concat(S, \"b\"), concat(S, \"c\"), concat(S, \"d\"), concat(S, \"e\"))")
            .unwrap();
    let est = estimate_formula_row_ops(&over_expr, rows);
    assert!(est < MAX_FORMULA_ROW_OPS, "expected ops under 50M budget, got {est}");
    let err = eval_column_expr(&over_expr, &ctx).expect_err("distinct retained key columns > 64 MiB must be rejected");
    assert!(matches!(err, TransformError::InvalidSpec { ref message } if message.contains("window key columns")), "unexpected error: {err:?}");
}

#[test]
fn window_order_by_work_estimate_rejects_high_key_count_before_column_reads() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use curvebook_transform::{FormulaContext, MAX_FORMULA_ROW_OPS, TransformError, estimate_formula_row_ops, eval_column_expr, parse_formula};

    struct UntouchedLargeContext {
        rows: usize,
        col_calls: AtomicUsize,
    }

    impl FormulaContext for UntouchedLargeContext {
        fn row_count(&self) -> usize {
            self.rows
        }

        fn resolve_column_index(&self, name: &str) -> Option<usize> {
            name.eq_ignore_ascii_case("A").then_some(0)
        }

        fn column_count(&self) -> usize {
            1
        }

        fn column_values(&self, _col_idx: usize) -> Option<Vec<FormulaValue>> {
            self.col_calls.fetch_add(1, Ordering::Relaxed);
            Some(vec![FormulaValue::Number(1.0); self.rows])
        }

        fn resolve_info_constant(&self, _name: &str) -> Option<FormulaValue> {
            None
        }
    }

    // 200,000 rows (`ceil(log2(200_000)) == 18`) with 20 `ORDER BY` keys:
    // linear AST ops = (1 + 20) * 200,000 = 4,200,000 (< 50M),
    // sort comparison ops = 200,000 * 18 * 20 = 72,000,000 => total 76,200,000 (> 50M).
    let rows = 200_000_usize;
    let keys = vec!["A"; 20].join(", ");
    let expr = parse_formula(&format!("row_number() OVER (ORDER BY {keys})")).unwrap();
    let estimated = estimate_formula_row_ops(&expr, rows);
    assert_eq!(estimated, 76_200_000);
    assert!(estimated > MAX_FORMULA_ROW_OPS);

    let ctx = UntouchedLargeContext { rows, col_calls: AtomicUsize::new(0) };
    let err = eval_column_expr(&expr, &ctx).expect_err("oversized window ORDER BY comparison work must fail upfront");
    assert_eq!(err, TransformError::FormulaWorkLimitExceeded { ops: estimated, limit: MAX_FORMULA_ROW_OPS });
    assert_eq!(ctx.col_calls.load(Ordering::Relaxed), 0, "column_values must not be invoked when pre-flight sort estimate exceeds limit");
}

#[test]
fn window_order_by_merge_sort_polls_cooperative_cancellation_promptly() {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use curvebook_transform::{FormulaContext, TransformError, eval_column_expr_cancellable, parse_formula};

    struct CancelOnFinalKeyContext<'a> {
        rows: usize,
        cancel_on_col: Option<usize>,
        cancelled: &'a AtomicBool,
        reads: AtomicUsize,
    }

    impl FormulaContext for CancelOnFinalKeyContext<'_> {
        fn row_count(&self) -> usize {
            self.rows
        }

        fn resolve_column_index(&self, name: &str) -> Option<usize> {
            match name.to_ascii_uppercase().as_str() {
                "K0" => Some(0),
                "K1" => Some(1),
                "K2" => Some(2),
                "K3" => Some(3),
                _ => None,
            }
        }

        fn column_count(&self) -> usize {
            4
        }

        fn column_values(&self, col_idx: usize) -> Option<Vec<FormulaValue>> {
            self.reads.fetch_add(1, Ordering::Relaxed);
            if self.cancel_on_col == Some(col_idx) {
                // Flip cancellation as the last ORDER BY column finishes loading so `sort_partitions`
                // observes it during its 512-comparison batch flush on Pass 0.
                self.cancelled.store(true, Ordering::Relaxed);
            }
            Some(vec![FormulaValue::Number(1.0); self.rows])
        }

        fn resolve_info_constant(&self, _name: &str) -> Option<FormulaValue> {
            None
        }
    }

    let expr = parse_formula("row_number() OVER (ORDER BY K0, K1, K2, K3)").unwrap();

    // 1. Pre-cancelled flag aborts before loading any key columns.
    let pre = AtomicBool::new(true);
    let ctx_pre = CancelOnFinalKeyContext { rows: 2_048, cancel_on_col: None, cancelled: &pre, reads: AtomicUsize::new(0) };
    assert_eq!(eval_column_expr_cancellable(&expr, &ctx_pre, Some(&pre)), Err(TransformError::Cancelled));
    assert_eq!(ctx_pre.reads.load(Ordering::Relaxed), 0);

    // 2. Flag flipped when final key `K3` loads aborts inside `sort_partitions` on the 512-comparison flush.
    let mid = AtomicBool::new(false);
    let ctx_mid = CancelOnFinalKeyContext { rows: 2_048, cancel_on_col: Some(3), cancelled: &mid, reads: AtomicUsize::new(0) };
    assert_eq!(eval_column_expr_cancellable(&expr, &ctx_mid, Some(&mid)), Err(TransformError::Cancelled));
    assert_eq!(ctx_mid.reads.load(Ordering::Relaxed), 4);
}

#[test]
fn window_order_by_merge_sort_d1_oracles_degenerate_nulls_and_tie_stability() {
    use curvebook_transform::{FormulaContext, estimate_formula_row_ops, eval_column_expr, parse_formula};

    // Helper: invert 1-based `row_number()` output into the exact sorted sequence of 0-based row indices.
    let sorted_indices_from_row_numbers = |vals: &[FormulaValue]| -> Vec<usize> {
        let mut pairs: Vec<(usize, usize)> = vals
            .iter()
            .enumerate()
            .map(|(orig_r, v)| {
                let pos = v.as_finite_f64().expect("row_number must be finite") as usize;
                (pos, orig_r)
            })
            .collect();
        pairs.sort_unstable_by_key(|&(pos, _)| pos);
        for (i, &(pos, _)) in pairs.iter().enumerate() {
            assert_eq!(pos, i + 1, "row_number must form a 1..=N bijection");
        }
        pairs.into_iter().map(|(_, orig_r)| orig_r).collect()
    };

    // 1. 0-row degenerate table.
    let mut empty_mv = MultipleVariablesTable::new(1, 0).unwrap();
    empty_mv.variables[0].title = String::from("A");
    let empty_s = sheet("ord-0", TableArchetype::MultipleVariables(empty_mv));
    let rn_expr = parse_formula("row_number() OVER (ORDER BY A DESC NULLS FIRST)").unwrap();
    assert_eq!(estimate_formula_row_ops(&rn_expr, 0), 0);
    assert!(evaluate_formula_for_sheet("row_number() OVER (ORDER BY A DESC NULLS FIRST)", &empty_s, None).unwrap().is_empty());
    assert!(evaluate_formula_for_sheet("sum(A) OVER (ORDER BY A ASC NULLS LAST ROWS UNBOUNDED PRECEDING)", &empty_s, None).unwrap().is_empty());

    // 2. 1-row degenerate tables (finite, empty/Missing, and NaN).
    for cell in [num(42.0), empty(), num(f64::NAN)] {
        let one_s = mv_sheet("ord-1", &[("A", &[cell])]);
        for clause in ["ASC NULLS FIRST", "ASC NULLS LAST", "DESC NULLS FIRST", "DESC NULLS LAST"] {
            let out = evaluate_formula_for_sheet(&format!("row_number() OVER (ORDER BY A {clause})"), &one_s, None).unwrap();
            assert_eq!(out, vec![FormulaValue::Number(1.0)], "1-row clause `{clause}`");
        }
    }

    // 3. Missing + raw NaN + -0.0/+0.0 + finite numbers across NULLS FIRST / NULLS LAST & ASC / DESC,
    //    verifying exact tie stability (equal keys keep increasing original row indices).
    //    Row layout:
    //      0: Missing
    //      1: Number(10.0)
    //      2: Number(-0.0)
    //      3: Number(NaN)     (raw non-finite FormulaValue::Number bypassing from_f64)
    //      4: Number(0.0)
    //      5: Number(-5.0)
    //      6: Missing
    //      7: Number(10.0)
    struct RawNanOrderContext {
        col: Vec<FormulaValue>,
    }

    impl FormulaContext for RawNanOrderContext {
        fn row_count(&self) -> usize {
            self.col.len()
        }

        fn resolve_column_index(&self, name: &str) -> Option<usize> {
            name.eq_ignore_ascii_case("K").then_some(0)
        }

        fn column_count(&self) -> usize {
            1
        }

        fn column_values(&self, col_idx: usize) -> Option<Vec<FormulaValue>> {
            (col_idx == 0).then(|| self.col.clone())
        }

        fn resolve_info_constant(&self, _name: &str) -> Option<FormulaValue> {
            None
        }
    }

    let raw_ctx = RawNanOrderContext {
        col: vec![
            FormulaValue::Missing,
            FormulaValue::Number(10.0),
            FormulaValue::Number(-0.0),
            FormulaValue::Number(f64::NAN),
            FormulaValue::Number(0.0),
            FormulaValue::Number(-5.0),
            FormulaValue::Missing,
            FormulaValue::Number(10.0),
        ],
    };

    // Missing/NaN group in original order: [0, 3, 6]
    // -5.0: [5]
    // -0.0 / +0.0 tie group in original order: [2, 4]
    // 10.0 tie group in original order: [1, 7]
    for (clause, expected_order) in [
        ("ASC NULLS FIRST", vec![0, 3, 6, 5, 2, 4, 1, 7]),
        ("ASC NULLS LAST", vec![5, 2, 4, 1, 7, 0, 3, 6]),
        ("DESC NULLS FIRST", vec![0, 3, 6, 1, 7, 2, 4, 5]),
        ("DESC NULLS LAST", vec![1, 7, 2, 4, 5, 0, 3, 6]),
    ] {
        let ast = parse_formula(&format!("row_number() OVER (ORDER BY K {clause})")).unwrap();
        let rn = eval_column_expr(&ast, &raw_ctx).unwrap();
        assert_eq!(sorted_indices_from_row_numbers(&rn), expected_order, "failed order oracle for `{clause}`");
    }

    // 4. Multi-pass bottom-up merge sort stability oracle across odd/even `ceil(log2(m))` pass counts
    //    and leftover run tails, including case-insensitive text ties + secondary numeric key + ties on both.
    let labels = ["beta", "Alpha", "BETA", "alpha", "Gamma", "ALPHA", "Beta"];
    for m in [2_usize, 3, 4, 5, 7, 8, 9, 15, 16, 17, 31, 32, 33] {
        let t_cells: Vec<Cell> = (0..m)
            .map(|r| {
                if r % 6 == 0 {
                    empty()
                } else if r % 11 == 0 {
                    num(f64::NAN)
                } else {
                    txt(labels[r % labels.len()])
                }
            })
            .collect();
        let sec_cells: Vec<Cell> = (0..m).map(|r| num(((r * 3) % 4) as f64)).collect();
        let s = mv_sheet("ord-oracle", &[("Txt", &t_cells), ("Sec", &sec_cells)]);

        // Independent D1 reference oracle for `ORDER BY Txt ASC NULLS FIRST, Sec DESC`:
        // `(null_rank, lower_text, -sec_val, orig_row_index)` sorted with `Ord` (lexicographical + stable by `orig_row_index`).
        let mut expected: Vec<usize> = (0..m).collect();
        expected.sort_by_key(|&r| {
            let is_null = r % 6 == 0 || r % 11 == 0;
            let null_rank = u8::from(!is_null);
            let lower = if is_null { String::new() } else { labels[r % labels.len()].to_ascii_lowercase() };
            let neg_sec = -(((r * 3) % 4) as i64);
            (null_rank, lower, neg_sec, r)
        });

        let rn = evaluate_formula_for_sheet("row_number() OVER (ORDER BY Txt ASC NULLS FIRST, Sec DESC)", &s, None).unwrap();
        assert_eq!(sorted_indices_from_row_numbers(&rn), expected, "mismatch at partition length m={m}");
    }
}

#[test]
fn calculated_dag_rejects_aggregate_text_exceeding_shared_budget() {
    use curvebook_transform::MAX_MATERIALIZED_TEXT_BYTES;

    // 5,120 rows * 4,096-byte literal = 20 MiB per calculated column (each well below 64 MiB).
    let rows = 5_120_usize;
    let payload_4k = "x".repeat(4_096);
    assert_eq!(rows * payload_4k.len(), 20 * 1024 * 1024);
    assert!(rows * payload_4k.len() < MAX_MATERIALIZED_TEXT_BYTES);

    // 1. Four scalar-broadcast calculated columns (4 * 20 MiB = 80 MiB > 64 MiB) must be rejected.
    let mut mv_broadcast = MultipleVariablesTable::new(5, rows).unwrap();
    mv_broadcast.variables[0].title = String::from("Seed");
    let lit_formula = format!("=\"{payload_4k}\"");
    for col in 1..=4 {
        mv_broadcast.variables[col].title = format!("T{col}");
        mv_broadcast.variables[col].set_calculated_formula(&lit_formula);
    }
    let err = evaluate_calculated_variables(&mut mv_broadcast, None).expect_err("80 MiB aggregate DAG text must exceed 64 MiB budget");
    assert!(matches!(err, TransformError::InvalidSpec { ref message } if message.contains("text")), "unexpected error: {err:?}");
    drop(mv_broadcast);

    // 2. Non-broadcast `concat` and direct `[Col]` copy outputs are also charged against the shared 64 MiB budget:
    //    Col 1 = 20 MiB literal, Col 2 = concat([T1], [T1]) (40 MiB, total 60 MiB <= 64 MiB succeeds alone),
    //    Col 3 = [T1] (20 MiB copy, total 80 MiB > 64 MiB fails).
    let mut mv_within = MultipleVariablesTable::new(3, rows).unwrap();
    mv_within.variables[0].title = String::from("Seed");
    mv_within.variables[1].title = String::from("T1");
    mv_within.variables[1].set_calculated_formula(&lit_formula);
    mv_within.variables[2].title = String::from("T2");
    mv_within.variables[2].set_calculated_formula("=concat([T1], [T1])");
    assert_eq!(evaluate_calculated_variables(&mut mv_within, None).unwrap(), vec![1, 2]);
    drop(mv_within);

    let mut mv_copy_over = MultipleVariablesTable::new(4, rows).unwrap();
    mv_copy_over.variables[0].title = String::from("Seed");
    mv_copy_over.variables[1].title = String::from("T1");
    mv_copy_over.variables[1].set_calculated_formula(&lit_formula);
    mv_copy_over.variables[2].title = String::from("T2");
    mv_copy_over.variables[2].set_calculated_formula("=concat([T1], [T1])");
    mv_copy_over.variables[3].title = String::from("T3");
    mv_copy_over.variables[3].set_calculated_formula("=[T1]");
    let copy_err = evaluate_calculated_variables(&mut mv_copy_over, None).expect_err("80 MiB via concat + column copy must exceed 64 MiB budget");
    assert!(matches!(copy_err, TransformError::InvalidSpec { ref message } if message.contains("text")), "unexpected error: {copy_err:?}");
}

#[test]
fn calculated_dag_enforces_shared_work_limit_across_columns() {
    use curvebook_transform::{MAX_FORMULA_ROW_OPS, estimate_formula_row_ops};

    // 10,000 rows * (1,000 Var nodes + 999 Binary nodes = 1,999 ops/row) = 19,990,000 ops per column (< 50M).
    // Three calculated columns sum to 59,970,000 ops (> 50M) and must fail with FormulaWorkLimitExceeded.
    let rows = 10_000_usize;
    let per_col_formula = format!("={}", vec!["A"; 1_000].join(" + "));
    let parsed = parse_formula(&per_col_formula).unwrap();
    let per_col_ops = estimate_formula_row_ops(&parsed, rows);
    assert!(per_col_ops < MAX_FORMULA_ROW_OPS, "single column ({per_col_ops}) must fit under {MAX_FORMULA_ROW_OPS}");
    assert!(per_col_ops * 3 > MAX_FORMULA_ROW_OPS, "three columns ({}) must exceed {MAX_FORMULA_ROW_OPS}", per_col_ops * 3);

    let mut mv = MultipleVariablesTable::new(4, rows).unwrap();
    mv.variables[0].title = String::from("A");
    for r in 0..rows {
        mv.variables[0].cells[r] = Cell::number(1.0);
    }
    for col in 1..=3 {
        mv.variables[col].title = format!("C{col}");
        mv.variables[col].set_calculated_formula(&per_col_formula);
    }
    let sentinel = Cell::number(777.0);
    mv.variables[1].cells[0] = sentinel.clone();

    let err = evaluate_calculated_variables(&mut mv, None).expect_err("cumulative DAG ops > 50M must fail");
    assert_eq!(err, TransformError::FormulaWorkLimitExceeded { ops: per_col_ops * 3, limit: MAX_FORMULA_ROW_OPS });
    assert_eq!(mv.variables[1].cells[0], sentinel, "upfront DAG work rejection must not touch column 1");
}

#[test]
fn calculated_dag_rolls_back_staged_outputs_on_mid_dag_budget_failure() {
    // 10,240 rows * 4,096 bytes = 40 MiB per column:
    // Col 1 evaluates 40 MiB (succeeds in staging), Col 2 evaluates another 40 MiB (80 MiB > 64 MiB -> fails).
    // Pre-existing sentinel cells in BOTH Col 1 and Col 2 must remain completely intact!
    let rows = 10_240_usize;
    let payload_4k = "z".repeat(4_096);
    let formula_40m = format!("=\"{payload_4k}\"");

    let mut mv = MultipleVariablesTable::new(3, rows).unwrap();
    mv.variables[0].title = String::from("Input");
    mv.variables[1].title = String::from("StageOne");
    mv.variables[2].title = String::from("StageTwo");

    for r in 0..rows {
        mv.variables[0].cells[r] = Cell::number(r as f64);
        mv.variables[1].cells[r] = if r == 3 {
            let mut c = Cell::text("sentinel-col1-excl");
            c.excluded = true;
            c
        } else {
            Cell::text(format!("sentinel-col1-{r}"))
        };
        mv.variables[2].cells[r] = Cell::number(-(r as f64) - 100.0);
    }
    mv.variables[1].set_calculated_formula(&formula_40m);
    mv.variables[2].set_calculated_formula("=concat([StageOne], \"!\")");

    let expected_vars = mv.variables.clone();
    let err = evaluate_calculated_variables(&mut mv, None).expect_err("col 1 (40 MiB) + col 2 (>40 MiB) must exceed 64 MiB");
    assert!(matches!(err, TransformError::InvalidSpec { .. }), "unexpected error: {err:?}");
    assert_eq!(mv.variables, expected_vars, "failed DAG evaluation must not commit partial column 1 outputs");
}

#[test]
fn nested_concat_and_text_copy_outputs_enforce_budget_without_double_charging() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use curvebook_transform::{FormulaContext, FormulaEvalBudget, MAX_FORMULA_ROW_OPS, eval_column_expr_with_budget};

    struct TextAndFlagContext {
        texts: Vec<FormulaValue>,
        flags: Vec<FormulaValue>,
        missing: Vec<FormulaValue>,
        text_reads: AtomicUsize,
    }

    impl FormulaContext for TextAndFlagContext {
        fn row_count(&self) -> usize {
            self.texts.len()
        }

        fn resolve_column_index(&self, name: &str) -> Option<usize> {
            match name.to_ascii_uppercase().as_str() {
                "S" => Some(0),
                "F" => Some(1),
                "M" => Some(2),
                _ => None,
            }
        }

        fn column_count(&self) -> usize {
            3
        }

        fn column_values(&self, col_idx: usize) -> Option<Vec<FormulaValue>> {
            match col_idx {
                0 => {
                    self.text_reads.fetch_add(1, Ordering::Relaxed);
                    Some(self.texts.clone())
                }
                1 => Some(self.flags.clone()),
                2 => Some(self.missing.clone()),
                _ => None,
            }
        }

        fn resolve_info_constant(&self, _name: &str) -> Option<FormulaValue> {
            None
        }
    }

    // 4,096 rows * 4,096 bytes = 16 MiB base text column `S`.
    let rows = 4_096_usize;
    let payload_4k = "a".repeat(4_096);
    let base_bytes = rows * payload_4k.len();
    let ctx = TextAndFlagContext {
        texts: vec![FormulaValue::Text(payload_4k.clone()); rows],
        flags: (0..rows).map(|r| FormulaValue::Number(if r % 2 == 0 { 1.0 } else { 0.0 })).collect(),
        missing: vec![FormulaValue::Missing; rows],
        text_reads: AtomicUsize::new(0),
    };

    // 1. Nested 16-branch `concat(concat(S, "0"), ..., concat(S, "15"))` must fail early on the
    //    64 MiB text budget instead of retaining all 16 evaluated branches simultaneously.
    let branches: Vec<String> = (0..16).map(|i| format!("concat(S, \"{i}\")")).collect();
    let nested_expr = parse_formula(&format!("concat({})", branches.join(", "))).unwrap();
    let mut default_budget = FormulaEvalBudget::default();
    let err = eval_column_expr_with_budget(&nested_expr, &ctx, None, &mut default_budget)
        .expect_err("nested concat exceeding 64 MiB cumulative text must fail");
    assert!(matches!(err, TransformError::InvalidSpec { ref message } if message.contains("text memory budget")), "unexpected error: {err:?}");
    assert_eq!(ctx.text_reads.load(Ordering::Relaxed), 1, "source column S must be cached and read only once");

    // 2. `if`, `coalesce`, and `lag` charge exact copied text bytes (never double-charging) and
    //    reject promptly when the remaining text budget is smaller than the materialized copy.
    let if_expr = parse_formula(&format!("if(F, S, \"{payload_4k}\")")).unwrap();
    let mut exact_if_budget = FormulaEvalBudget::new(MAX_FORMULA_ROW_OPS, base_bytes);
    let if_out = eval_column_expr_with_budget(&if_expr, &ctx, None, &mut exact_if_budget).unwrap();
    assert_eq!(if_out.len(), rows);
    assert_eq!(exact_if_budget.text_bytes_used(), base_bytes);

    let mut tight_if_budget = FormulaEvalBudget::new(MAX_FORMULA_ROW_OPS, base_bytes - 1);
    let if_err = eval_column_expr_with_budget(&if_expr, &ctx, None, &mut tight_if_budget).expect_err("tight budget must reject if text copy");
    assert!(matches!(if_err, TransformError::InvalidSpec { ref message } if message.contains("text memory budget")));

    let coal_expr = parse_formula("coalesce(M, S)").unwrap();
    let mut exact_coal_budget = FormulaEvalBudget::new(MAX_FORMULA_ROW_OPS, base_bytes);
    assert_eq!(eval_column_expr_with_budget(&coal_expr, &ctx, None, &mut exact_coal_budget).unwrap().len(), rows);
    assert_eq!(exact_coal_budget.text_bytes_used(), base_bytes);

    let lag_expr = parse_formula("lag(S, 1)").unwrap();
    let expected_lag_bytes = (rows - 1) * payload_4k.len();
    let mut exact_lag_budget = FormulaEvalBudget::new(MAX_FORMULA_ROW_OPS, expected_lag_bytes);
    assert_eq!(eval_column_expr_with_budget(&lag_expr, &ctx, None, &mut exact_lag_budget).unwrap().len(), rows);
    assert_eq!(exact_lag_budget.text_bytes_used(), expected_lag_bytes);
}

#[test]
fn reduction_after_concat_charges_intermediate_text_bytes_to_shared_budget() {
    use curvebook_transform::formula::eval::MultipleVariablesContext;
    use curvebook_transform::{FormulaEvalBudget, eval_column_expr_with_budget};

    // 4,096 rows * 4,096 bytes = 16 MiB base text column `S`.
    let rows = 4_096_usize;
    let payload_4k = "b".repeat(4_096);
    let expected_concat_bytes = rows * (payload_4k.len() + 1);

    // 1. Direct evaluation of `counta(concat(S, "1"))` returns numeric output yet still accounts
    //    for the ~16 MiB intermediate text buffer in `budget.text_bytes_used()`.
    let mut mv = MultipleVariablesTable::new(6, rows).unwrap();
    mv.variables[0].title = String::from("S");
    for r in 0..rows {
        mv.variables[0].cells[r] = Cell::text(payload_4k.clone());
    }
    let expr = parse_formula("counta(concat(S, \"1\"))").unwrap();
    let mut budget = FormulaEvalBudget::default();
    let out = {
        let ctx = MultipleVariablesContext { table: &mv, info_sheet: None };
        eval_column_expr_with_budget(&expr, &ctx, None, &mut budget).unwrap()
    };
    assert_eq!(out[0], FormulaValue::Number(rows as f64));
    assert_eq!(budget.text_bytes_used(), expected_concat_bytes);

    // 2. Five calculated columns doing `=counta(concat(S, "<k>"))` materialize ~80 MiB (> 64 MiB)
    //    across the shared DAG budget and must be rejected without mutating any column.
    for col in 1..=5 {
        mv.variables[col].title = format!("C{col}");
        mv.variables[col].cells[0] = Cell::number(-99.0);
        mv.variables[col].set_calculated_formula(&format!("=counta(concat(S, \"{col}\"))"));
    }
    let err = evaluate_calculated_variables(&mut mv, None).expect_err("5 * 16 MiB reduced concat columns must exceed 64 MiB budget");
    assert!(matches!(err, TransformError::InvalidSpec { ref message } if message.contains("text memory budget")), "unexpected error: {err:?}");
    assert_eq!(mv.variables[1].cells[0].active_number(), Some(-99.0), "staged rollback must preserve column 1");
}

#[test]
fn one_arg_rank_and_dense_rank_meter_sort_ops_and_poll_cancellation() {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use curvebook_transform::{
        FormulaContext, FormulaEvalBudget, MAX_MATERIALIZED_TEXT_BYTES, estimate_formula_row_ops, eval_column_expr_cancellable,
        eval_column_expr_with_budget,
    };

    struct RankCancelContext<'a> {
        vals: Vec<FormulaValue>,
        cancel_after_read: bool,
        cancelled: &'a AtomicBool,
        reads: AtomicUsize,
    }

    impl FormulaContext for RankCancelContext<'_> {
        fn row_count(&self) -> usize {
            self.vals.len()
        }

        fn resolve_column_index(&self, name: &str) -> Option<usize> {
            name.eq_ignore_ascii_case("X").then_some(0)
        }

        fn column_count(&self) -> usize {
            1
        }

        fn column_values(&self, col_idx: usize) -> Option<Vec<FormulaValue>> {
            if col_idx != 0 {
                return None;
            }
            self.reads.fetch_add(1, Ordering::Relaxed);
            if self.cancel_after_read {
                self.cancelled.store(true, Ordering::Relaxed);
            }
            Some(self.vals.clone())
        }

        fn resolve_info_constant(&self, _name: &str) -> Option<FormulaValue> {
            None
        }
    }

    // 2,048 rows in descending order maximize merge-sort comparisons (~11 * 2,048 / 2).
    let rows = 2_048_usize;
    let vals: Vec<FormulaValue> = (0..rows).map(|r| FormulaValue::Number((rows - r) as f64)).collect();
    let noop_cancel = AtomicBool::new(false);

    for formula in ["rank(X)", "dense_rank(X)"] {
        let expr = parse_formula(formula).unwrap();
        let estimated = estimate_formula_row_ops(&expr, rows);
        assert!(estimated >= rows * 11, "{formula} pre-flight estimate ({estimated}) must include O(N log N) sort ops");

        let ctx = RankCancelContext { vals: vals.clone(), cancel_after_read: false, cancelled: &noop_cancel, reads: AtomicUsize::new(0) };
        let mut budget = FormulaEvalBudget::default();
        let out = eval_column_expr_with_budget(&expr, &ctx, None, &mut budget).unwrap();
        assert_eq!(out[rows - 1], FormulaValue::Number(1.0));
        assert_eq!(out[0], FormulaValue::Number(rows as f64));
        assert!(budget.ops_used() > rows * 6, "{formula} runtime ops ({}) must meter O(N log N) sort comparisons", budget.ops_used());

        // Tight budget under the sort estimate must fail with FormulaWorkLimitExceeded.
        let mut tight = FormulaEvalBudget::new(rows * 4, MAX_MATERIALIZED_TEXT_BYTES);
        let err = eval_column_expr_with_budget(&expr, &ctx, None, &mut tight).expect_err("tight budget must reject 1-arg rank sort");
        assert!(matches!(err, TransformError::FormulaWorkLimitExceeded { .. }), "unexpected error for {formula}: {err:?}");

        // Cancellation triggered immediately as `X` finishes loading must abort inside `sort_partitions`.
        let mid_cancel = AtomicBool::new(false);
        let cancel_ctx = RankCancelContext { vals: vals.clone(), cancel_after_read: true, cancelled: &mid_cancel, reads: AtomicUsize::new(0) };
        assert_eq!(eval_column_expr_cancellable(&expr, &cancel_ctx, Some(&mid_cancel)), Err(TransformError::Cancelled));
        assert_eq!(cancel_ctx.reads.load(Ordering::Relaxed), 1);
    }
}

#[test]
fn rank_and_dense_rank_preserve_midrank_vs_competition_semantics_and_meter_ties() {
    use curvebook_transform::formula::eval::MultipleVariablesContext;
    use curvebook_transform::{FormulaEvalBudget, eval_column_expr_with_budget};

    // 1. Distinct tie semantics: 1-arg statistical average midranks + Missing propagation vs
    //    0-arg SQL competition ranking + NULLS ordering.
    let s = mv_sheet("rank-sem", &[("V", &[num(10.0), num(10.0), num(30.0), empty()])]);
    assert_eq!(
        evaluate_formula_for_sheet("rank(V)", &s, None).unwrap(),
        vec![FormulaValue::Number(1.5), FormulaValue::Number(1.5), FormulaValue::Number(3.0), FormulaValue::Missing]
    );
    assert_eq!(
        evaluate_formula_for_sheet("rank(V) OVER (ORDER BY V DESC)", &s, None).unwrap(),
        vec![FormulaValue::Number(2.5), FormulaValue::Number(2.5), FormulaValue::Number(1.0), FormulaValue::Missing]
    );
    assert_eq!(
        evaluate_formula_for_sheet("dense_rank(V)", &s, None).unwrap(),
        vec![FormulaValue::Number(1.0), FormulaValue::Number(1.0), FormulaValue::Number(2.0), FormulaValue::Missing]
    );
    assert_eq!(
        evaluate_formula_for_sheet("rank() OVER (ORDER BY V ASC NULLS LAST)", &s, None).unwrap(),
        vec![FormulaValue::Number(1.0), FormulaValue::Number(1.0), FormulaValue::Number(3.0), FormulaValue::Number(4.0)]
    );
    assert_eq!(
        evaluate_formula_for_sheet("dense_rank() OVER (ORDER BY V ASC NULLS LAST)", &s, None).unwrap(),
        vec![FormulaValue::Number(1.0), FormulaValue::Number(1.0), FormulaValue::Number(2.0), FormulaValue::Number(3.0)]
    );

    // 2. 0-arg tie scan in `eval_order_rank_into` meters all key comparisons across tied rows.
    let rows = 512_usize;
    let mut mv = MultipleVariablesTable::new(4, rows).unwrap();
    for k in 0..4 {
        mv.variables[k].title = format!("K{k}");
        for r in 0..rows {
            mv.variables[k].cells[r] = Cell::number(7.0);
        }
    }
    let ctx = MultipleVariablesContext { table: &mv, info_sheet: None };
    let rn_expr = parse_formula("row_number() OVER (ORDER BY K0, K1, K2, K3)").unwrap();
    let rank_expr = parse_formula("rank() OVER (ORDER BY K0, K1, K2, K3)").unwrap();
    let mut rn_budget = FormulaEvalBudget::default();
    let mut rank_budget = FormulaEvalBudget::default();
    let _ = eval_column_expr_with_budget(&rn_expr, &ctx, None, &mut rn_budget).unwrap();
    let rank_out = eval_column_expr_with_budget(&rank_expr, &ctx, None, &mut rank_budget).unwrap();
    assert!(rank_out.iter().all(|v| *v == FormulaValue::Number(1.0)));
    // Every adjacent tie check compares all 4 keys: `(rows - 1) * 4` extra ops beyond `row_number()`.
    assert_eq!(rank_budget.ops_used(), rn_budget.ops_used() + (rows - 1) * 4);
}

#[test]
fn wide_table_dag_resolution_matches_label_case_and_first_match_rules() {
    // 800-column table exercises bijective base-26 fallback (`A`=0, `E`=4, `AA`=26, `PI`=424, `ZZ`=701),
    // duplicate title first-match ordering, exact vs ASCII case-insensitive priority, `"e"` vs `"E"`,
    // and a 150-dependent star graph without quadratic DAG edge scans.
    let n_cols = 800_usize;
    let mut mv = MultipleVariablesTable::new(n_cols, 3).unwrap();
    for (idx, var) in mv.variables.iter_mut().enumerate() {
        var.title = format!("Col{idx}");
        for r in 0..3 {
            var.cells[r] = Cell::number((idx + r) as f64);
        }
    }
    // Duplicate titles: cols 10 and 11 -> must match col 10 (first match).
    mv.variables[10].title = String::from("Dup");
    mv.variables[11].title = String::from("Dup");
    // Case precedence: col 20 = "alpha", col 21 = "Alpha" -> exact `[Alpha]` hits 21, `[ALPHA]` hits 20.
    mv.variables[20].title = String::from("alpha");
    mv.variables[21].title = String::from("Alpha");
    // Base calculated column + 150 star dependents (500..650, keeping ZZ=701 as input) + label/constant checks.
    mv.variables[750].title = String::from("CalcBase");
    mv.variables[750].set_calculated_formula("=AA + PI + ZZ + [Dup] + [Alpha] + [ALPHA]");
    mv.variables[751].title = String::from("ConstCheck");
    mv.variables[751].set_calculated_formula("=E - e + pi");
    for col in 500..650 {
        mv.variables[col].set_calculated_formula("=CalcBase + 1");
    }

    validate_no_formula_cycle(&mv, 752, "=CalcBase + ConstCheck").unwrap();
    assert!(matches!(validate_no_formula_cycle(&mv, 750, "=[Col500] + 1"), Err(TransformError::CircularDependency { .. })));

    let order = evaluate_calculated_variables(&mut mv, None).unwrap();
    assert_eq!(order.len(), 152);
    assert_eq!(order[0], 750);

    // Row 0: AA(26) + PI(424) + ZZ(701) + Dup(10) + Alpha(21) + ALPHA(20) = 1202.
    assert_approx(mv.variables[750].cells[0].active_number().unwrap(), 1_202.0, 1e-12);
    assert_approx(mv.variables[500].cells[0].active_number().unwrap(), 1_203.0, 1e-12);
    assert_approx(mv.variables[649].cells[2].active_number().unwrap(), 1_202.0 + 12.0 + 1.0, 1e-12);
    // Row 0: E(col 4 = 4.0) - std::f64::consts::E + std::f64::consts::PI.
    assert_approx(mv.variables[751].cells[0].active_number().unwrap(), 4.0 - std::f64::consts::E + std::f64::consts::PI, 1e-12);
}

#[test]
fn read_only_formula_consumers_reuse_cached_column_without_redundant_reads() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use curvebook_transform::{FormulaContext, eval_column_expr};

    struct CountingContext {
        texts: Vec<FormulaValue>,
        nums: Vec<FormulaValue>,
        s_reads: AtomicUsize,
        x_reads: AtomicUsize,
    }

    impl FormulaContext for CountingContext {
        fn row_count(&self) -> usize {
            self.nums.len()
        }

        fn resolve_column_index(&self, name: &str) -> Option<usize> {
            match name.to_ascii_uppercase().as_str() {
                "S" => Some(0),
                "X" => Some(1),
                _ => None,
            }
        }

        fn column_count(&self) -> usize {
            2
        }

        fn column_values(&self, col_idx: usize) -> Option<Vec<FormulaValue>> {
            match col_idx {
                0 => {
                    self.s_reads.fetch_add(1, Ordering::Relaxed);
                    Some(self.texts.clone())
                }
                1 => {
                    self.x_reads.fetch_add(1, Ordering::Relaxed);
                    Some(self.nums.clone())
                }
                _ => None,
            }
        }

        fn resolve_info_constant(&self, _name: &str) -> Option<FormulaValue> {
            None
        }
    }

    let ctx = CountingContext {
        texts: vec![FormulaValue::Text(String::from("ok")), FormulaValue::Text(String::from("ok")), FormulaValue::Missing],
        nums: vec![FormulaValue::Number(2.0), FormulaValue::Number(4.0), FormulaValue::Number(6.0)],
        s_reads: AtomicUsize::new(0),
        x_reads: AtomicUsize::new(0),
    };
    let expr =
        parse_formula("counta(S) + isnan(S) + isvalid(S) + min(X, X + 1) + sum(X, X) + and(isvalid(S), X > 0) + cumsum(X) + rolling_mean(X, 2)")
            .unwrap();
    let out = eval_column_expr(&expr, &ctx).unwrap();
    assert_eq!(ctx.s_reads.load(Ordering::Relaxed), 1, "column S must be loaded once across all read-only consumers");
    assert_eq!(ctx.x_reads.load(Ordering::Relaxed), 1, "column X must be loaded once across all read-only consumers");
    // Row 1: counta(S)=2, isnan(S)=1, isvalid(S)=1, min(4,5)=4, sum(4,4)=8, and(1,1)=1, cumsum(2+4)=6, rolling_mean(2,4)=3 => 26.
    assert_eq!(out[1], FormulaValue::Number(26.0));
}
