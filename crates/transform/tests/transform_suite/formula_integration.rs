//! Integration tests combining `curvebook-transform-formula` expressions with `SelectAndTransform`
//! and `apply_import_link_pipeline` inside `curvebook-transform`.

use curvebook_doc::{
    Cell, CellCoord, DataSheet, DerivedColumnFormula, ImportFilterSpec, ImportLinkSpec, ImportPlacementSpec, InfoSheet, InternalLinkKind, LinkSource,
    PlacementMode, ResultCell, ResultTab, ResultTabKind, SheetCellRange, SheetId, TableArchetype, TableKind, TransformAnalysisSpec,
};
use curvebook_transform::{
    BinaryOp, Expr, FormulaValue, ImportPipelineOptions, ImportSourcePayload, ScalarEnv, SelectRule, TransformContext, TransformError, UnaryOp,
    apply_import_link_pipeline, eval_scalar_expr, evaluate_formula_for_sheet, execute_select, execute_select_with_derived, execute_transform,
    parse_formula,
};

use crate::common::{
    as_mv, as_xy, assert_approx, clipboard_spec, empty, excl, info_with_numbers, mv_empty, mv_sheet, num, result_sheet_with_tab, str_vec, txt,
    xy_single,
};

fn build_assay_mv_sheet() -> (DataSheet, InfoSheet) {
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
