//! Unit tests for private items of this module.

use std::collections::{BTreeSet, HashMap};

use crate::library::ParametricModel;

use crate::dsl::ast::{BinaryOp, DatasetFilter, Expr, UnaryOp};
use crate::dsl::compile::compile_expr;
use crate::dsl::limits::{MAX_BESSEL_ORDER, MAX_DATASET_EXPANSION, MAX_DSL_INT_ORDER, MAX_DSL_U64_ARG, MAX_PARSE_DEPTH, MAX_POLYGAMMA_ORDER};
use crate::dsl::model::CompiledDslModel;
use crate::dsl::ode::integrate_rk45;
use crate::dsl::special::{
    dsl_bessel_i, dsl_bessel_i_nu, dsl_bessel_i_nu_scaled, dsl_bessel_j, dsl_bessel_j_nu, dsl_bessel_k, dsl_bessel_k_nu, dsl_bessel_k_nu_scaled,
    dsl_bessel_y, dsl_bessel_y_nu, dsl_hyp2f1, parse_nonneg_u32_order, parse_nonneg_u64_exact,
};
use crate::dsl::statements::{DslSection, collect_free_idents, expr_references_y, parse_dataset_prefix, parse_section_header};

#[test]
fn rk45_tiny_and_non_finite_spans_do_not_panic_or_hang() {
    let tiny = integrate_rk45(0.0, 1e-10, 2.0, |_t, y| Some(-y)).unwrap();
    assert!((tiny - 2.0 * (-1e-10_f64).exp()).abs() < 1e-14);
    assert!(integrate_rk45(f64::NAN, 1.0, 1.0, |_t, y| Some(-y)).is_none());
    assert!(integrate_rk45(0.0, f64::NAN, 1.0, |_t, y| Some(-y)).is_none());
    assert!(integrate_rk45(0.0, f64::INFINITY, 1.0, |_t, y| Some(-y)).is_none());
    assert!(integrate_rk45(-1e308, 1e308, 1.0, |_t, _y| Some(0.0)).is_none());
}

#[test]
fn clamp_and_bessel_guard_extremes() {
    let clamp_m = CompiledDslModel::compile("c", "Y = clamp(X, a, b)").unwrap();
    assert_eq!(clamp_m.eval(&[1.0], &[f64::NAN, f64::NAN], 0), None);
    assert_eq!(clamp_m.eval(&[5.0], &[0.0, f64::INFINITY], 0), Some(5.0));

    assert!(dsl_bessel_j(i32::MIN, 1.0).is_none());
    assert!(dsl_bessel_j(1_000_000, 1.0).is_none());
    assert!(dsl_bessel_y(i32::MIN, 1.0).is_none());
    assert!(dsl_bessel_y(1_000_000, 1.0).is_none());

    let jm = CompiledDslModel::compile("jn", "Y = jn(n, X)").unwrap();
    assert_eq!(jm.eval(&[1.0], &[-1e12], 0), None);
    assert_eq!(jm.eval(&[1.0], &[f64::NAN], 0), None);
}

#[test]
fn dataset_prefix_caps_expansion_and_overflow() {
    let ok = parse_dataset_prefix("<0:9999> Y = X", 1).unwrap();
    assert!(matches!(ok.0, DatasetFilter::Include(v) if v.len() == MAX_DATASET_EXPANSION));
    assert!(parse_dataset_prefix("<0:10000> Y = X", 1).is_err());
    assert!(parse_dataset_prefix("<0:18446744073709551615> Y = X", 1).is_err());
}

#[test]
fn parser_depth_limit_and_iterative_ast_walkers_prevent_stack_overflow() {
    let ok_src = format!("Y = {}X{}", "(".repeat(MAX_PARSE_DEPTH), ")".repeat(MAX_PARSE_DEPTH));
    assert!(CompiledDslModel::compile("ok_depth", &ok_src).is_ok());

    let too_deep = format!("Y = {}X{}", "(".repeat(MAX_PARSE_DEPTH + 1), ")".repeat(MAX_PARSE_DEPTH + 1));
    assert!(CompiledDslModel::compile("too_deep", &too_deep).is_err());

    let too_many_unary = format!("Y = {}X", "-".repeat(MAX_PARSE_DEPTH + 1));
    assert!(CompiledDslModel::compile("unary_deep", &too_many_unary).is_err());

    let mut deep = Expr::Ident("Y".to_owned());
    for _ in 0..20_000 {
        deep = Expr::Unary { op: UnaryOp::Neg, rhs: Box::new(deep) };
    }
    assert!(expr_references_y(&deep));
    let mut seen = BTreeSet::new();
    let mut order = Vec::new();
    collect_free_idents(&deep, &BTreeSet::new(), &mut seen, &mut order);
    let mut code = Vec::new();
    compile_expr(&deep, &HashMap::new(), &HashMap::new(), &mut code).unwrap();
    assert_eq!(code.len(), 20_001);
    drop(deep);
}

#[test]
fn deep_expr_all_variants_clone_and_debug_without_stack_overflow() {
    let handle = std::thread::Builder::new()
        .stack_size(512 * 1024)
        .spawn(|| {
            let mut expr = Expr::Ident("X".to_owned());
            for step in 0..50_000_usize {
                expr = match step % 4 {
                    0 => Expr::Unary { op: UnaryOp::Neg, rhs: Box::new(expr) },
                    1 => Expr::Binary { op: BinaryOp::Add, lhs: Box::new(expr), rhs: Box::new(Expr::Num(1.0)) },
                    2 => Expr::Call { name: "sin".to_owned(), args: vec![Expr::Num(0.5), expr] },
                    _ => Expr::If { cond: Box::new(Expr::Ident("k".to_owned())), then_br: Box::new(expr), else_br: Box::new(Expr::Num(0.0)) },
                };
            }
            let cloned = expr.clone();
            let dbg_orig = format!("{expr:?}");
            let dbg_cloned = format!("{cloned:?}");
            assert_eq!(dbg_orig, dbg_cloned);
            assert!(dbg_orig.contains("Unary"));
            assert!(dbg_orig.contains("Binary"));
            assert!(dbg_orig.contains("Call"));
            assert!(dbg_orig.contains("If"));
            assert!(dbg_orig.contains("Ident"));
            assert!(dbg_orig.contains("Num"));

            let mut empty_call = Expr::Call { name: "f".to_owned(), args: Vec::new() };
            for _ in 0..10 {
                empty_call = Expr::Call { name: "g".to_owned(), args: vec![empty_call] };
            }
            assert_eq!(format!("{empty_call:?}"), format!("{:?}", empty_call.clone()));
            drop(cloned);
            drop(expr);
        })
        .unwrap();
    handle.join().unwrap();
}

#[test]
fn bessel_in_kn_enforce_max_order_and_section_header_export_works() {
    assert!(dsl_bessel_i(MAX_BESSEL_ORDER + 1, 2.0).is_none());
    assert!(dsl_bessel_i(-(MAX_BESSEL_ORDER + 1), 2.0).is_none());
    assert!(dsl_bessel_k(MAX_BESSEL_ORDER + 1, 2.0).is_none());
    assert!(dsl_bessel_k(-(MAX_BESSEL_ORDER + 1), 2.0).is_none());

    assert_eq!(parse_section_header("[Equation]", 1).unwrap(), Some(DslSection::Equation));
    assert_eq!(parse_section_header("[Initial Value]", 1).unwrap(), Some(DslSection::InitialValues));
    assert_eq!(parse_section_header("[Derived Scalars]", 1).unwrap(), Some(DslSection::Transforms));
    assert_eq!(parse_section_header("Y = A * X", 1).unwrap(), None);
}

#[test]
fn bessel_y_handles_subnormal_and_non_positive_inputs() {
    for bad in [0.0, -0.0, -1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(dsl_bessel_y(0, bad).is_none(), "dsl_bessel_y(0, {bad:?}) must return None");
        assert!(dsl_bessel_y(1, bad).is_none(), "dsl_bessel_y(1, {bad:?}) must return None");
    }

    let min_subnormal = f64::from_bits(1);

    // Y0(5e-324) ~= (2/pi) * (ln(x/2) + gamma) ~= -474.6; must not underflow, hang, or panic.
    let y0 = dsl_bessel_y(0, min_subnormal).expect("Y0(min_subnormal) is finite");
    let expected_y0 = core::f64::consts::FRAC_2_PI * (min_subnormal.ln() - core::f64::consts::LN_2 + core::f64::consts::EULER_GAMMA);
    assert!((y0 - expected_y0).abs() <= 1e-12 * expected_y0.abs());

    // Y1(5e-324) ~= -2/(pi*x) overflows f64 -> clean None, no NaN/hang/panic.
    assert!(dsl_bessel_y(1, min_subnormal).is_none());
    assert!(dsl_bessel_y(2, min_subnormal).is_none());

    // Via compiled DSL VM as well.
    let m0 = CompiledDslModel::compile("y0_sub", "Y = y0(X)").unwrap();
    let eval_y0 = m0.eval(&[min_subnormal], &[], 0).expect("DSL y0(5e-324) should succeed");
    assert!((eval_y0 - expected_y0).abs() <= 1e-12 * expected_y0.abs());

    let m1 = CompiledDslModel::compile("y1_sub", "Y = y1(X)").unwrap();
    assert_eq!(m1.eval(&[min_subnormal], &[], 0), None);
}

#[test]
fn hyp2f1_near_one_small_positive_b_or_c_minus_b_matches_math_oracle() {
    // Near-integer c - a - b with small positive b or c - b and z > 0.5 must match curvebook-math
    // accurately without truncation (`CB-439`).
    let cases = [
        (0.999_91, 1e-4, 1.0, 0.8),
        (0.999_01, 1e-3, 1.0, 0.8),
        (0.990_01, 1e-2, 1.0, 0.8),
        (1e-5, 0.5, 0.5 + 1e-4, 0.8),
        (1e-5, 0.5, 0.5 + 1e-3, 0.75),
        (1e-5, 0.5, 0.5 + 1e-2, 0.9),
    ];
    for (a, b, c, z) in cases {
        let got = dsl_hyp2f1(a, b, c, z).unwrap_or_else(|| panic!("dsl_hyp2f1({a}, {b}, {c}, {z}) returned None"));
        let expected = curvebook_math::special::hyp2f1(a, b, c, z).unwrap_or_else(|e| panic!("math::hyp2f1({a}, {b}, {c}, {z}) failed: {e:?}"));
        let rel = (got - expected).abs() / expected.abs().max(1e-300);
        assert!(rel <= 1e-9, "hyp2f1({a}, {b}, {c}, {z}): got={got}, expected={expected}, rel={rel:.3e}");
    }
}

#[test]
fn dsl_lexer_records_exact_byte_spans() {
    let src = "a1 + 2.5e-1 * (X)";
    let tokens = crate::dsl::compile::tokenize_spans_for_test(src).expect("valid tokens");
    let slices: Vec<&str> = tokens.iter().map(|t| src.get(t.span.start..t.span.end).expect("valid token span")).collect();
    assert_eq!(slices, vec!["a1", "+", "2.5e-1", "*", "(", "X", ")"]);
    assert_eq!(tokens[0].span, crate::error::DslSpan::new(0, 2));
    assert_eq!(tokens[4].span, crate::error::DslSpan::new(14, 15));
    assert_eq!(tokens[6].span, crate::error::DslSpan::new(16, 17));
}

#[test]
fn dsl_diagnostics_report_unmatched_and_mismatched_delimiters_with_secondary_spans() {
    // Unclosed `(` paired with EOF.
    let unclosed_src = "1 + (X * 2";
    let diag = crate::dsl::diagnose_expression(unclosed_src).expect_err("unclosed paren");
    assert_eq!(diag.primary_span, crate::error::DslSpan::point(unclosed_src.len()));
    let (sec_span, sec_label) = diag.secondary_span.as_ref().expect("secondary span for opening delimiter");
    assert_eq!(*sec_span, crate::error::DslSpan::new(4, 5));
    assert!(sec_label.contains('('));
    assert!(diag.hints.iter().any(|h| h.contains(')')));

    // Mismatched `[` closed with `}` -> primary at `}`, secondary at `[`.
    let mismatch_src = "[X + 1}";
    let diag = crate::dsl::diagnose_expression(mismatch_src).expect_err("mismatched bracket");
    assert_eq!(diag.primary_span, crate::error::DslSpan::new(6, 7));
    let (sec_span, sec_label) = diag.secondary_span.as_ref().expect("secondary span for opening bracket");
    assert_eq!(*sec_span, crate::error::DslSpan::new(0, 1));
    assert!(sec_label.contains('['));
    assert!(diag.hints.iter().any(|h| h.contains("Replace `}` with `]`")));

    // Mismatched `{` closed with `)` -> primary at `)`, secondary at `{`.
    let brace_src = "{X + 1)";
    let diag = crate::dsl::diagnose_expression(brace_src).expect_err("mismatched brace");
    assert_eq!(diag.primary_span, crate::error::DslSpan::new(6, 7));
    assert_eq!(diag.secondary_span.as_ref().map(|(s, _)| *s), Some(crate::error::DslSpan::new(0, 1)));

    // Unclosed function call `sin(X` -> primary at EOF, secondary at `(`.
    let call_src = "sin(X";
    let diag = crate::dsl::diagnose_expression(call_src).expect_err("unclosed call");
    assert_eq!(diag.primary_span, crate::error::DslSpan::point(call_src.len()));
    assert_eq!(diag.secondary_span.as_ref().map(|(s, _)| *s), Some(crate::error::DslSpan::new(3, 4)));
    assert!(diag.hints.iter().any(|h| h.contains("sin")));
}

#[test]
fn dsl_diagnostics_report_duplicate_definitions_and_unknown_fn_or_ident_hints() {
    // Duplicate parameter definition pairs offending redefinition with prior definition span.
    let prior = crate::error::DslSpan::new(0, 2);
    let dup = crate::error::DslSpan::new(10, 12);
    let diag = crate::dsl::check_duplicate_definitions(&[("Kd", prior), ("Kd", dup)], "parameter").expect_err("duplicate parameter");
    assert_eq!(diag.primary_span, dup);
    assert_eq!(diag.secondary_span.as_ref().map(|(s, _)| *s), Some(prior));
    assert!(diag.message.contains("Kd"));
    assert!(!diag.hints.is_empty());

    // Unknown function with close typo gets a "Did you mean" hint and exact span.
    let diag = crate::dsl::diagnose_expression("2 * sinn(X)").expect_err("unknown function");
    assert_eq!(diag.primary_span, crate::error::DslSpan::new(4, 8));
    assert!(diag.hints.iter().any(|h| h.contains("Did you mean `sin`?")));

    // Unknown symbol in compile_ident_diagnostic gets a close-match hint from params.
    let mut params = HashMap::new();
    params.insert("Vmax".to_owned(), 0);
    let locals_map = HashMap::new();
    let resolver = crate::dsl::parser::LocalResolver::Flat(&locals_map);
    let mut code = Vec::new();
    let sym_diag = crate::dsl::compile::compile_ident_diagnostic("Vmx", crate::error::DslSpan::new(0, 3), &resolver, &params, &mut code)
        .expect_err("unknown symbol");
    assert_eq!(sym_diag.primary_span, crate::error::DslSpan::new(0, 3));
    assert!(sym_diag.hints.iter().any(|h| h.contains("Did you mean `Vmax`?")));

    // Case-only parameter typo (`vmax` vs `Vmax`) also gets suggested instead of being skipped at dist == 0.
    let case_diag = crate::dsl::compile::compile_ident_diagnostic("vmax", crate::error::DslSpan::new(0, 4), &resolver, &params, &mut code)
        .expect_err("case mismatch symbol");
    assert!(case_diag.hints.iter().any(|h| h.contains("Did you mean `Vmax`?")));

    // Alias built-ins `zinv` / `zpdf` are included in function typo suggestions.
    let zinv_diag = crate::dsl::diagnose_expression("znv(0.5)").expect_err("unknown zinv typo");
    assert!(zinv_diag.hints.iter().any(|h| h.contains("Did you mean `zinv`?")));

    // FitError::dsl_compile_with_diagnostic preserves DslCompileError variant and Display compatibility.
    let fit_err = crate::error::FitError::dsl_compile_with_diagnostic(2, 5, &diag);
    match &fit_err {
        crate::error::FitError::DslCompileError { message, line, column } => {
            assert_eq!((*line, *column), (2, 5));
            assert!(message.contains("Unknown function `sinn`"));
            assert!(message.contains("Did you mean `sin`?"));
        }
        other => panic!("expected DslCompileError, got {other:?}"),
    }
    assert!(fit_err.to_string().contains("equation compile error at line 2, column 5"));
}

#[test]
fn parse_errors_report_the_column_within_the_whole_line() {
    let position = |src: &str| match CompiledDslModel::compile("m", src).unwrap_err() {
        crate::error::FitError::DslCompileError { line, column, .. } => (line, column),
        other => panic!("{other:?}"),
    };
    // An unclosed parenthesis is reported where it opens.
    assert_eq!(position("Y = Bottom + (Top - Bottom"), (1, 14));
    assert_eq!(position("Y = Top +"), (1, 10));
    assert_eq!(position("Y = Top + )"), (1, 11));
    assert_eq!(position("Y = Top $ 2").1, 9);
}

#[test]
fn name_suggestions_do_not_depend_on_hash_order() {
    let messages: BTreeSet<String> =
        (0..32).map(|_| CompiledDslModel::compile("m", "[Transforms]\nZ = X * K3\n[Model]\nY = K1*X + K2").unwrap_err().to_string()).collect();
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert!(messages.iter().all(|m| m.contains("K1")), "{messages:?}");
}

#[test]
fn integer_order_validators_enforce_exactness_and_caps() {
    assert_eq!(parse_nonneg_u32_order(0.0, MAX_DSL_INT_ORDER), Some(0));
    assert_eq!(parse_nonneg_u32_order(-0.0, MAX_DSL_INT_ORDER), Some(0));
    assert_eq!(parse_nonneg_u32_order(42.0 + 1e-13, MAX_DSL_INT_ORDER), Some(42));
    assert_eq!(parse_nonneg_u32_order(f64::from(MAX_POLYGAMMA_ORDER), MAX_POLYGAMMA_ORDER), Some(MAX_POLYGAMMA_ORDER));
    assert_eq!(parse_nonneg_u32_order(f64::from(MAX_POLYGAMMA_ORDER) + 1.0, MAX_POLYGAMMA_ORDER), None);
    assert_eq!(parse_nonneg_u32_order(f64::from(MAX_DSL_INT_ORDER), MAX_DSL_INT_ORDER), Some(MAX_DSL_INT_ORDER));
    assert_eq!(parse_nonneg_u32_order(f64::from(MAX_DSL_INT_ORDER) + 1.0, MAX_DSL_INT_ORDER), None);

    for bad in [-1.0, -1e-15, 0.5, 2.0 + 1e-11, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(parse_nonneg_u32_order(bad, MAX_DSL_INT_ORDER), None, "u32 order must reject {bad:?}");
        assert_eq!(parse_nonneg_u64_exact(bad), None, "u64 arg must reject {bad:?}");
    }

    assert_eq!(parse_nonneg_u64_exact(0.0), Some(0));
    assert_eq!(parse_nonneg_u64_exact(-0.0), Some(0));
    assert_eq!(parse_nonneg_u64_exact(MAX_DSL_U64_ARG as f64), Some(MAX_DSL_U64_ARG));
    assert_eq!(parse_nonneg_u64_exact((MAX_DSL_U64_ARG as f64) + 1.0), None);
}

#[test]
fn real_order_bessel_wrappers_match_integer_bits_and_enforce_order_cap() {
    for n in [-3_i32, 0, 1, 2, 7] {
        let nf = f64::from(n);
        assert_eq!(dsl_bessel_j_nu(nf, 2.5).unwrap().to_bits(), dsl_bessel_j(n, 2.5).unwrap().to_bits());
        assert_eq!(dsl_bessel_y_nu(nf, 2.5).unwrap().to_bits(), dsl_bessel_y(n, 2.5).unwrap().to_bits());
        assert_eq!(dsl_bessel_i_nu(nf, 2.5).unwrap().to_bits(), dsl_bessel_i(n, 2.5).unwrap().to_bits());
        assert_eq!(dsl_bessel_k_nu(nf, 2.5).unwrap().to_bits(), dsl_bessel_k(n, 2.5).unwrap().to_bits());
        assert_eq!(dsl_bessel_i_nu_scaled(nf, 2.5).unwrap().to_bits(), curvebook_math::special::bessel_i_scaled(n, 2.5).unwrap().to_bits());
        assert_eq!(dsl_bessel_k_nu_scaled(nf, 2.5).unwrap().to_bits(), curvebook_math::special::bessel_k_scaled(n, 2.5).unwrap().to_bits());
    }

    let over = f64::from(MAX_BESSEL_ORDER) + 0.5;
    for bad_nu in [over, -over, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(dsl_bessel_j_nu(bad_nu, 2.0).is_none());
        assert!(dsl_bessel_y_nu(bad_nu, 2.0).is_none());
        assert!(dsl_bessel_i_nu(bad_nu, 2.0).is_none());
        assert!(dsl_bessel_k_nu(bad_nu, 2.0).is_none());
        assert!(dsl_bessel_i_nu_scaled(bad_nu, 2.0).is_none());
        assert!(dsl_bessel_k_nu_scaled(bad_nu, 2.0).is_none());
    }
}
