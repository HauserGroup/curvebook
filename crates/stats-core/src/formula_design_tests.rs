use super::*;

#[test]
fn projected_single_column_count_handles_continuous_and_categorical_levels() {
    let vals = [1.0, 2.0, 3.0];
    let cont = FormulaPredictorColumn::Continuous { name: "x", values: &vals };
    assert_eq!(projected_single_column_count(&cont, false), 1);
    assert_eq!(projected_single_column_count(&cont, true), 1);

    let levels4: Vec<String> = ["A", "B", "C", "D"].iter().map(|s| (*s).to_owned()).collect();
    let idx = [0, 1, 2, 3];
    let cat4 = FormulaPredictorColumn::Categorical { name: "g", levels: &levels4, level_indices: &idx };
    assert_eq!(projected_single_column_count(&cat4, false), 3);
    assert_eq!(projected_single_column_count(&cat4, true), 4);

    let empty_levels: Vec<String> = Vec::new();
    let cat0 = FormulaPredictorColumn::Categorical { name: "empty", levels: &empty_levels, level_indices: &[] };
    assert_eq!(projected_single_column_count(&cat0, false), 0);
    assert_eq!(projected_single_column_count(&cat0, true), 0);

    let one_level = vec![String::from("only")];
    let cat1 = FormulaPredictorColumn::Categorical { name: "single", levels: &one_level, level_indices: &[0] };
    assert_eq!(projected_single_column_count(&cat1, false), 0);
    assert_eq!(projected_single_column_count(&cat1, true), 1);
}

#[test]
fn validate_formula_design_budget_enforces_exact_cap_and_rejects_overflow() {
    let vals = [1.0, 2.0, 3.0, 4.0];
    let levels4: Vec<String> = ["A", "B", "C", "D"].iter().map(|s| (*s).to_owned()).collect();
    let idx4 = [0, 1, 2, 3];
    let preds = [
        FormulaPredictorColumn::Categorical { name: "g", levels: &levels4, level_indices: &idx4 },
        FormulaPredictorColumn::Continuous { name: "x", values: &vals },
    ];
    // Intercept (1) + g (3) + x (1) + g:x (3*1) = 8 columns.
    let formula =
        ModelFormulaSpec { include_intercept: true, terms: vec![FormulaTerm::Main(0), FormulaTerm::Main(1), FormulaTerm::Interaction2(0, 1)] };
    assert_eq!(validate_formula_design_budget(&preds, &formula, CategoricalCoding::ReferenceFirst, 4).expect("valid budget"), 8);

    // CB-1605: Without Main(x), `g + g:x` expands `g` to full indicators (4 cols) in `g:x`:
    // Intercept (1) + g (3) + g:x (4*1) = 8 columns.
    let nested_slope_formula = ModelFormulaSpec { include_intercept: true, terms: vec![FormulaTerm::Main(0), FormulaTerm::Interaction2(0, 1)] };
    assert_eq!(validate_formula_design_budget(&preds, &nested_slope_formula, CategoricalCoding::ReferenceFirst, 4).expect("nested slope budget"), 8);

    // Exact cap: MAX_FORMULA_DESIGN_COLS + 1 levels -> MAX_FORMULA_DESIGN_COLS reference columns.
    let cap_levels: Vec<String> = (0..=MAX_FORMULA_DESIGN_COLS).map(|i| format!("L{i}")).collect();
    let cap_pred = [FormulaPredictorColumn::Categorical { name: "big", levels: &cap_levels, level_indices: &[0] }];
    let at_cap = ModelFormulaSpec { include_intercept: false, terms: vec![FormulaTerm::Main(0)] };
    assert_eq!(
        validate_formula_design_budget(&cap_pred, &at_cap, CategoricalCoding::ReferenceFirst, 1).expect("exact cap accepted"),
        MAX_FORMULA_DESIGN_COLS
    );

    // One column over cap (adding intercept) must fail with formula_design_columns.
    let over_cap = ModelFormulaSpec { include_intercept: true, terms: vec![FormulaTerm::Main(0)] };
    let err =
        validate_formula_design_budget(&cap_pred, &over_cap, CategoricalCoding::ReferenceFirst, 1).expect_err("over-cap formula must be rejected");
    assert!(matches!(err, StatsError::InvalidParameter { name: "formula_design_columns", .. }));

    // Matrix element budget exceeded must fail with matrix_elements.
    let elem_err = validate_formula_design_budget(&cap_pred, &at_cap, CategoricalCoding::ReferenceFirst, MAX_MATRIX_ELEMENTS)
        .expect_err("excess matrix elements must be rejected");
    assert!(matches!(elem_err, StatsError::InvalidParameter { name: "matrix_elements", .. }));

    // Empty formula (0 columns) must fail with EmptyInput.
    let empty = ModelFormulaSpec { include_intercept: false, terms: Vec::new() };
    assert!(matches!(validate_formula_design_budget(&preds, &empty, CategoricalCoding::ReferenceFirst, 4), Err(StatsError::EmptyInput)));

    // Duplicate interaction column must fail with interaction_duplicate_column.
    let dup_inter = ModelFormulaSpec { include_intercept: true, terms: vec![FormulaTerm::Interaction2(0, 0)] };
    let dup_err =
        validate_formula_design_budget(&preds, &dup_inter, CategoricalCoding::ReferenceFirst, 4).expect_err("duplicate interaction must fail");
    assert!(matches!(dup_err, StatsError::InvalidParameter { name: "interaction_duplicate_column", .. }));
}

#[test]
fn f59a_entry_order_baseline_and_binary_outcome_polarity_survive_row_zero_exclusion() {
    // 1. Logistic binary text outcome: excluding row 0 (`No`) preserves `No -> 0, Yes -> 1`.
    let mut mv = MultipleVariablesTable::new(2, 4).unwrap();
    mv.variables[0].title = String::from("Outcome");
    mv.variables[0].lock_role(VariableRole::Categorical);
    mv.variables[1].title = String::from("Treatment");
    mv.variables[1].lock_role(VariableRole::Categorical);
    for (r, (out_lbl, trt_lbl)) in [("No", "Control"), ("Yes", "Drug"), ("No", "Control"), ("Yes", "Drug")].iter().enumerate() {
        mv.variables[0].cells[r] = Cell::text(*out_lbl);
        mv.variables[1].cells[r] = Cell::text(*trt_lbl);
    }
    mv.variables[0].cells[0].excluded = true;
    mv.variables[1].cells[0].excluded = true;

    let enc = encode_binary_outcome_column(&mv.variables[0], 4).expect("binary encoding");
    assert_eq!(enc.negative_label, "No");
    assert_eq!(enc.positive_label, "Yes");
    assert_eq!(enc.values, vec![None, Some(1.0), Some(0.0), Some(1.0)]);

    // 2. GLM / Cox categorical predictor: retained_rows starting with `Drug` keeps `Control` as reference level 0.
    let retained_single: Vec<Vec<Option<RetainedMvPred>>> = vec![
        vec![Some(RetainedMvPred::Categorical(String::from("Drug")))],
        vec![Some(RetainedMvPred::Categorical(String::from("Control")))],
        vec![Some(RetainedMvPred::Categorical(String::from("Drug")))],
    ];
    let resolved = resolve_mv_categorical_levels(&mv, &[1], &[true], &[true], &[], &retained_single, |r| r.as_slice()).expect("levels");
    assert_eq!(resolved, vec![Some(vec![String::from("Control"), String::from("Drug")])]);

    // 3. Excluding ALL rows of the EntryOrder default reference (`Control`) fails with `reference_levels` instead of silently promoting `Drug`.
    mv.variables[1].cells[2].excluded = true;
    let retained_no_ctrl: Vec<Vec<Option<RetainedMvPred>>> =
        vec![vec![Some(RetainedMvPred::Categorical(String::from("Drug")))], vec![Some(RetainedMvPred::Categorical(String::from("High")))]];
    let err = resolve_mv_categorical_levels(&mv, &[1], &[true], &[true], &[], &retained_no_ctrl, |r| r.as_slice())
        .expect_err("all-excluded default reference level must fail");
    assert!(matches!(err, StatsError::InvalidParameter { name: "reference_levels", value } if (value - 1.0).abs() < 1e-12), "{err:?}");
}

#[test]
fn f59d_pinned_binary_levels_and_logistic_outcome_encoding() {
    use curvebook_doc::{LevelNumbering, LevelOrderKind, LevelOrderSpec};

    let numberings = vec![
        LevelNumbering::single(0, vec![String::from("Yes"), String::from("No")]),
        LevelNumbering::single(1, vec![String::from("OnlyOne")]),
        LevelNumbering::single(2, vec![String::from("Dup"), String::from("Dup")]),
    ];
    assert_eq!(pinned_binary_levels(&numberings, 0), Some([String::from("Yes"), String::from("No")]));
    assert_eq!(pinned_binary_levels(&numberings, 1), None);
    assert_eq!(pinned_binary_levels(&numberings, 2), None);
    assert_eq!(pinned_binary_levels(&numberings, 9), None);

    // Pinned polarity overrides column level_order (Alphabetical would put No -> 0, Yes -> 1).
    let mut mv = MultipleVariablesTable::new(1, 4).unwrap();
    mv.variables[0].title = String::from("Outcome");
    mv.variables[0].lock_role(VariableRole::Categorical);
    mv.variables[0].level_order = LevelOrderSpec { order: LevelOrderKind::Alphabetical, reversed: false };
    for (r, lbl) in ["No", "Yes", "No", "Yes"].into_iter().enumerate() {
        mv.variables[0].cells[r] = Cell::text(lbl);
    }
    let pinned = [String::from("Yes"), String::from("No")];
    let enc = encode_binary_outcome_column_with_pinned(&mv.variables[0], 4, Some(&pinned)).expect("pinned encoding");
    assert_eq!(enc.negative_label, "Yes");
    assert_eq!(enc.positive_label, "No");
    assert_eq!(enc.values, vec![Some(1.0), Some(0.0), Some(1.0), Some(0.0)]);

    // Excluding all rows of one pinned level fails with `logistic_text_levels`.
    mv.variables[0].cells[1].excluded = true;
    mv.variables[0].cells[3].excluded = true;
    let miss_err = encode_binary_outcome_column_with_pinned(&mv.variables[0], 4, Some(&pinned)).expect_err("missing pinned level must fail");
    assert!(matches!(miss_err, StatsError::InvalidParameter { name: "logistic_text_levels", .. }), "{miss_err:?}");

    // Adding a 3rd active text level also fails with `logistic_text_levels`.
    mv.variables[0].cells[1].excluded = false;
    mv.variables[0].cells[3] = Cell::text("Maybe");
    let extra_err = encode_binary_outcome_column_with_pinned(&mv.variables[0], 4, Some(&pinned)).expect_err("3rd active text level must fail");
    assert!(matches!(extra_err, StatsError::InvalidParameter { name: "logistic_text_levels", .. }), "{extra_err:?}");
}
