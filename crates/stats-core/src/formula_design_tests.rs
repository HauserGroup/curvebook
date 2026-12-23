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
    let nested_slope_formula =
        ModelFormulaSpec { include_intercept: true, terms: vec![FormulaTerm::Main(0), FormulaTerm::Interaction2(0, 1)] };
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
    let err = validate_formula_design_budget(&cap_pred, &over_cap, CategoricalCoding::ReferenceFirst, 1)
        .expect_err("over-cap formula must be rejected");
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
