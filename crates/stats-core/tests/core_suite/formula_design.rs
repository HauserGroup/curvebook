use curvebook_doc::{FormulaTerm, ModelFormulaSpec};
use curvebook_math::linalg::solve_linear_least_squares;
use curvebook_stats_core::formula_design::{CategoricalCoding, FormulaPredictorColumn, compile_formula_design};

#[test]
fn compiled_design_matrix_numerical_rank_distinguishes_full_rank_and_collinear() {
    let x1 = [1.0, 2.0, 3.0, 4.0, 5.0];
    let x2 = [1.0, 4.0, 9.0, 16.0, 25.0];
    let x_collinear = [5.0, 7.0, 9.0, 11.0, 13.0]; // 2 * x1 + 3
    let zeros = [0.0; 5];

    let full_preds =
        [FormulaPredictorColumn::Continuous { name: "x1", values: &x1 }, FormulaPredictorColumn::Continuous { name: "x2", values: &x2 }];
    let full_formula = ModelFormulaSpec { include_intercept: true, terms: vec![FormulaTerm::Main(0), FormulaTerm::Main(1)] };
    // oracle: exact linear-algebraic rank of full-rank, collinear, intercept-only, and zero design matrices
    let full = compile_formula_design(&full_preds, &full_formula, CategoricalCoding::ReferenceFirst).expect("full rank compile");
    assert_eq!(full.matrix.ncols(), 3);
    assert_eq!(full.numerical_rank().expect("full rank svd"), 3);

    let collinear_preds = [
        FormulaPredictorColumn::Continuous { name: "x1", values: &x1 },
        FormulaPredictorColumn::Continuous { name: "x_lin", values: &x_collinear },
    ];
    let collinear = compile_formula_design(&collinear_preds, &full_formula, CategoricalCoding::ReferenceFirst).expect("collinear compile");
    assert_eq!(collinear.matrix.ncols(), 3);
    assert_eq!(collinear.numerical_rank().expect("collinear svd"), 2);

    let intercept_only = ModelFormulaSpec { include_intercept: true, terms: Vec::new() };
    let intercept_dm = compile_formula_design(&full_preds, &intercept_only, CategoricalCoding::ReferenceFirst).expect("intercept compile");
    assert_eq!(intercept_dm.numerical_rank().expect("intercept svd"), 1);

    let zero_preds = [FormulaPredictorColumn::Continuous { name: "z", values: &zeros }];
    let zero_formula = ModelFormulaSpec { include_intercept: false, terms: vec![FormulaTerm::Main(0)] };
    let zero_dm = compile_formula_design(&zero_preds, &zero_formula, CategoricalCoding::ReferenceFirst).expect("zero compile");
    assert_eq!(zero_dm.numerical_rank().expect("zero svd"), 0);
}

#[test]
fn interaction_without_continuous_main_effect_fits_separate_group_slopes() {
    // CB-1605: Wilkinson & Rogers (1973) marginality — `g + g:x` must span the same column space
    // as `g + x + g:x` (separate intercept and slope per group) under both SumToZero and ReferenceFirst coding.
    let levels = vec![String::from("A"), String::from("B")];
    let g_idx = [0, 0, 0, 0, 1, 1, 1, 1];
    let x = [1.0, 2.0, 3.0, 4.0, 1.0, 2.0, 3.0, 4.0];
    let y = [2.1, 3.9, 6.2, 7.8, 1.2, 0.9, 1.1, 0.8];
    let preds = [
        FormulaPredictorColumn::Categorical { name: "g", levels: &levels, level_indices: &g_idx },
        FormulaPredictorColumn::Continuous { name: "x", values: &x },
    ];
    let full_formula =
        ModelFormulaSpec { include_intercept: true, terms: vec![FormulaTerm::Main(0), FormulaTerm::Main(1), FormulaTerm::Interaction2(0, 1)] };
    let nested_formula =
        ModelFormulaSpec { include_intercept: true, terms: vec![FormulaTerm::Main(0), FormulaTerm::Interaction2(0, 1)] };

    for coding in [CategoricalCoding::SumToZero, CategoricalCoding::ReferenceFirst, CategoricalCoding::ReferenceFirstNoInterceptFull] {
        let full_dm = compile_formula_design(&preds, &full_formula, coding).expect("full design");
        let nested_dm = compile_formula_design(&preds, &nested_formula, coding).expect("nested design");
        assert_eq!(nested_dm.matrix.ncols(), 4, "g + g:x must produce 4 full-rank columns for {coding:?}");
        assert_eq!(nested_dm.numerical_rank().expect("rank"), 4);

        let (sol_full, _) = solve_linear_least_squares(&full_dm.matrix, &y).expect("full OLS");
        let (sol_nested, _) = solve_linear_least_squares(&nested_dm.matrix, &y).expect("nested OLS");
        assert!(
            (sol_nested.rss - sol_full.rss).abs() < 1e-12,
            "g + g:x RSS ({}) must match full model RSS ({}) for {coding:?}",
            sol_nested.rss,
            sol_full.rss
        );
        // oracle: exact analytical closed-form OLS residual sum of squares for A={2.1,3.9,6.2,7.8}, B={1.2,0.9,1.1,0.8} is 0.132.
        assert!((sol_nested.rss - 0.132).abs() < 1e-12, "expected RSS = 0.132, got {}", sol_nested.rss);
    }

    // Two categorical factors with `1 + g1:g2` (neither main effect) must produce k1*k2 - 1 contrasts (full rank k1*k2 with intercept).
    let g2_levels = vec![String::from("L1"), String::from("L2"), String::from("L3")];
    let g1_idx = [0, 0, 0, 1, 1, 1];
    let g2_idx = [0, 1, 2, 0, 1, 2];
    let cat_preds = [
        FormulaPredictorColumn::Categorical { name: "g1", levels: &levels, level_indices: &g1_idx },
        FormulaPredictorColumn::Categorical { name: "g2", levels: &g2_levels, level_indices: &g2_idx },
    ];
    let int_only = ModelFormulaSpec { include_intercept: true, terms: vec![FormulaTerm::Interaction2(0, 1)] };
    for coding in [CategoricalCoding::SumToZero, CategoricalCoding::ReferenceFirst] {
        let dm = compile_formula_design(&cat_preds, &int_only, coding).expect("1 + g1:g2");
        assert_eq!(dm.matrix.ncols(), 6);
        assert_eq!(dm.numerical_rank().expect("rank"), 6);
    }
}
