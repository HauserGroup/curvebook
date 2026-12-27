use curvebook_doc::{FormulaTerm, ModelFormulaSpec};
use curvebook_math::linalg::{DenseMatrix, solve_linear_least_squares, svd};
use curvebook_stats_core::formula_design::{CategoricalCoding, FormulaPredictorColumn, compile_formula_design};

#[test]
fn compiled_design_matrix_numerical_rank_distinguishes_full_rank_and_collinear() {
    let x1 = [1.0, 2.0, 3.0, 4.0, 5.0];
    let x2 = [1.0, 4.0, 9.0, 16.0, 25.0];
    let x_collinear = [5.0, 7.0, 9.0, 11.0, 13.0]; // 2 * x1 + 3
    let zeros = [0.0; 5];

    let full_preds = [FormulaPredictorColumn::Continuous { name: "x1", values: &x1 }, FormulaPredictorColumn::Continuous { name: "x2", values: &x2 }];
    let full_formula = ModelFormulaSpec { include_intercept: true, terms: vec![FormulaTerm::Main(0), FormulaTerm::Main(1)] };
    // oracle: exact linear-algebraic rank of full-rank, collinear, intercept-only, and zero design matrices
    let full = compile_formula_design(&full_preds, &full_formula, CategoricalCoding::ReferenceFirst).expect("full rank compile");
    assert_eq!(full.matrix.ncols(), 3);
    assert_eq!(full.numerical_rank().expect("full rank svd"), 3);

    let collinear_preds =
        [FormulaPredictorColumn::Continuous { name: "x1", values: &x1 }, FormulaPredictorColumn::Continuous { name: "x_lin", values: &x_collinear }];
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
    let nested_formula = ModelFormulaSpec { include_intercept: true, terms: vec![FormulaTerm::Main(0), FormulaTerm::Interaction2(0, 1)] };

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

#[test]
fn every_formula_spans_the_requested_model_without_redundant_columns() {
    // oracle: exact linear-algebra identity: the model space is the column space of the over-complete design
    // (all level indicators of every term), whose rank needs no coding rule.
    let factor = |name: &str, n: usize| (0..n).map(|i| format!("{name}{i}")).collect::<Vec<_>>();
    let levels = [factor("g", 2), factor("h", 3), factor("k", 2)];
    let n = 48;
    let codes: [Vec<usize>; 3] = [(0..n).map(|i| i % 2).collect(), (0..n).map(|i| (i / 2) % 3).collect(), (0..n).map(|i| (i / 6) % 2).collect()];
    let x: Vec<f64> = (0..n).map(|i| ((i * i * 7 + 3 * i) % 31) as f64 / 10.0 - 1.4).collect();
    let mut preds: Vec<FormulaPredictorColumn<'_>> =
        levels.iter().zip(&codes).map(|(l, c)| FormulaPredictorColumn::Categorical { name: "f", levels: l, level_indices: c }).collect();
    preds.push(FormulaPredictorColumn::Continuous { name: "x", values: &x });

    let columns_of = |t: &FormulaTerm| match *t {
        FormulaTerm::Main(a) => vec![a],
        FormulaTerm::Interaction2(a, b) => vec![a, b],
        FormulaTerm::Interaction3(a, b, c) => vec![a, b, c],
        ref other => panic!("no columns for {other:?}"),
    };
    let candidates = [
        FormulaTerm::Interaction3(0, 1, 3),
        FormulaTerm::Interaction2(0, 1),
        FormulaTerm::Interaction2(2, 0),
        FormulaTerm::Interaction2(0, 3),
        FormulaTerm::Interaction2(3, 1),
        FormulaTerm::Main(0),
        FormulaTerm::Main(1),
        FormulaTerm::Main(2),
        FormulaTerm::Main(3),
        FormulaTerm::Interaction3(0, 1, 2),
    ];
    let (mut checked, mut refused) = (0, 0);
    for mask in 1_u32..1 << candidates.len() {
        let terms: Vec<FormulaTerm> = candidates.iter().enumerate().filter(|&(i, _)| mask & (1 << i) != 0).map(|(_, &t)| t).collect();
        for (include_intercept, coding) in [
            (true, CategoricalCoding::ReferenceFirst),
            (true, CategoricalCoding::SumToZero),
            (false, CategoricalCoding::ReferenceFirst),
            (false, CategoricalCoding::ReferenceFirstNoInterceptFull),
        ] {
            // Without an intercept, `ReferenceFirst` leaves the constant to the Cox baseline hazard.
            let constant_elsewhere = !include_intercept && coding == CategoricalCoding::ReferenceFirst;
            let mut full: Vec<Vec<f64>> = if include_intercept || constant_elsewhere { vec![vec![1.0; n]] } else { Vec::new() };
            for term in &terms {
                let mut product = vec![vec![1.0; n]];
                for c in columns_of(term) {
                    let part: Vec<Vec<f64>> = match preds[c] {
                        FormulaPredictorColumn::Continuous { values, .. } => vec![values.to_vec()],
                        FormulaPredictorColumn::Categorical { levels, level_indices, .. } => {
                            (0..levels.len()).map(|l| level_indices.iter().map(|&i| f64::from(u8::from(i == l))).collect()).collect()
                        }
                    };
                    product = product.iter().flat_map(|a| part.iter().map(|b| a.iter().zip(b).map(|(u, v)| u * v).collect())).collect();
                }
                full.extend(product);
            }
            let overcomplete = DenseMatrix::from_fn(n, full.len(), |r, c| full[c][r]).unwrap();
            let expected = svd(&overcomplete).unwrap().rank() - usize::from(constant_elsewhere);

            let spec = ModelFormulaSpec { include_intercept, terms: terms.clone() };
            match compile_formula_design(&preds, &spec, coding) {
                Ok(design) => {
                    let got = (design.matrix.ncols(), design.numerical_rank().unwrap());
                    assert_eq!(got, (expected, expected), "(columns, rank) for {terms:?}, intercept {include_intercept}, {coding:?}");
                    checked += 1;
                }
                // Three-factor interactions with only some of their margins are refused by design.
                Err(_) => {
                    assert!(terms.contains(&FormulaTerm::Interaction3(0, 1, 2)), "refused {terms:?}");
                    refused += 1;
                }
            }
        }
    }
    assert!(checked > 2_000 && refused > 0, "checked {checked}, refused {refused}");
}

#[test]
fn issue_647_no_intercept_single_level_factor_keeps_constant() {
    // oracle: exact linear-algebra identity: a 1-level categorical factor g has full indicator g[A] = 1,
    // so `0 + g + x` spans span(1, x) (rank 2) under ReferenceFirstNoInterceptFull (Wilkinson & Rogers 1973).
    let g_levels = vec![String::from("A")];
    let g_idx = [0_usize; 6];
    let h_levels = vec![String::from("H0"), String::from("H1")];
    let h_idx = [0, 1, 0, 1, 0, 1];
    let x = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
    let y = [5.0, 7.0, 9.0, 11.0, 13.0, 15.0]; // exact 3 + 2 * x

    let preds = [
        FormulaPredictorColumn::Categorical { name: "g", levels: &g_levels, level_indices: &g_idx },
        FormulaPredictorColumn::Continuous { name: "x", values: &x },
        FormulaPredictorColumn::Categorical { name: "h", levels: &h_levels, level_indices: &h_idx },
    ];

    // 1. `0 + g + x` emits [g[A], x] of rank 2 and recovers intercept = 3, slope = 2.
    let spec_0_g_x = ModelFormulaSpec { include_intercept: false, terms: vec![FormulaTerm::Main(0), FormulaTerm::Main(1)] };
    let dm = compile_formula_design(&preds, &spec_0_g_x, CategoricalCoding::ReferenceFirstNoInterceptFull).expect("0 + g + x");
    assert_eq!(dm.column_names, vec!["g[A]", "x"]);
    assert_eq!(dm.matrix.ncols(), 2);
    assert_eq!(dm.numerical_rank().unwrap(), 2);
    let (sol, _) = solve_linear_least_squares(&dm.matrix, &y).unwrap();
    assert!((sol.coefficients[0] - 3.0).abs() < 1e-12 && (sol.coefficients[1] - 2.0).abs() < 1e-12);
    assert!(sol.rss < 1e-24);

    // 2. `0 + g` alone emits [g[A]] (rank 1), `0 + g + h`, `0 + h + g`, and `0 + g:h` all span
    //    rank 2, and `1 + g + x` keeps 2 columns without duplicating the constant.
    for (spec, coding, exp_cols) in [
        (ModelFormulaSpec { include_intercept: false, terms: vec![FormulaTerm::Main(0)] }, CategoricalCoding::ReferenceFirstNoInterceptFull, 1),
        (
            ModelFormulaSpec { include_intercept: false, terms: vec![FormulaTerm::Main(0), FormulaTerm::Main(2)] },
            CategoricalCoding::ReferenceFirstNoInterceptFull,
            2,
        ),
        (
            ModelFormulaSpec { include_intercept: false, terms: vec![FormulaTerm::Main(2), FormulaTerm::Main(0)] },
            CategoricalCoding::ReferenceFirstNoInterceptFull,
            2,
        ),
        (
            ModelFormulaSpec { include_intercept: false, terms: vec![FormulaTerm::Interaction2(0, 2)] },
            CategoricalCoding::ReferenceFirstNoInterceptFull,
            2,
        ),
        (
            ModelFormulaSpec { include_intercept: true, terms: vec![FormulaTerm::Main(0), FormulaTerm::Main(1)] },
            CategoricalCoding::ReferenceFirstNoInterceptFull,
            2,
        ),
        // Cox PH (`ReferenceFirst`, no intercept) absorbs constant into baseline hazard, so 1-level `g` drops cleanly.
        (
            ModelFormulaSpec { include_intercept: false, terms: vec![FormulaTerm::Main(0), FormulaTerm::Main(1)] },
            CategoricalCoding::ReferenceFirst,
            1,
        ),
    ] {
        let compiled = compile_formula_design(&preds, &spec, coding).expect("compile single-level formula");
        assert_eq!((compiled.matrix.ncols(), compiled.numerical_rank().unwrap()), (exp_cols, exp_cols), "spec={spec:?}, coding={coding:?}");
    }

    // 3. Degenerate 0-level factor must not mark the constant as spanned when compiling `0 + empty + h`.
    let empty_levels: Vec<String> = Vec::new();
    let empty_preds = [
        FormulaPredictorColumn::Categorical { name: "empty", levels: &empty_levels, level_indices: &g_idx },
        FormulaPredictorColumn::Categorical { name: "h", levels: &h_levels, level_indices: &h_idx },
    ];
    let dm_empty = compile_formula_design(
        &empty_preds,
        &ModelFormulaSpec { include_intercept: false, terms: vec![FormulaTerm::Main(0), FormulaTerm::Main(1)] },
        CategoricalCoding::ReferenceFirstNoInterceptFull,
    )
    .expect("0 + empty + h");
    assert_eq!((dm_empty.matrix.ncols(), dm_empty.numerical_rank().unwrap()), (2, 2));
}
