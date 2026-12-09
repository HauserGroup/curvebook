//! Unit tests for private items of this module.

use std::collections::{BTreeSet, HashMap};

use crate::library::ParametricModel;

use crate::dsl::ast::{BinaryOp, DatasetFilter, Expr, UnaryOp};
use crate::dsl::compile::compile_expr;
use crate::dsl::limits::{MAX_BESSEL_ORDER, MAX_DATASET_EXPANSION, MAX_PARSE_DEPTH};
use crate::dsl::model::CompiledDslModel;
use crate::dsl::ode::integrate_rk45;
use crate::dsl::special::{
    bessel_dd_consts, bessel_in_counted, bessel_jn, bessel_kn_counted, bessel_y0, bessel_y1, bessel_yn, hyp2f1_counted, ln_dd,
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

    assert!(bessel_jn(i32::MIN, 1.0).is_nan());
    assert!(bessel_jn(1_000_000, 1.0).is_nan());
    assert!(bessel_yn(i32::MIN, 1.0).is_none());
    assert!(bessel_yn(1_000_000, 1.0).is_none());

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
    assert!(bessel_in_counted(MAX_BESSEL_ORDER + 1, 2.0, 10_000).0.is_none());
    assert!(bessel_in_counted(-(MAX_BESSEL_ORDER + 1), 2.0, 10_000).0.is_none());
    assert!(bessel_kn_counted(MAX_BESSEL_ORDER + 1, 2.0, 10_000).0.is_none());
    assert!(bessel_kn_counted(-(MAX_BESSEL_ORDER + 1), 2.0, 10_000).0.is_none());

    assert_eq!(parse_section_header("[Equation]", 1).unwrap(), Some(DslSection::Equation));
    assert_eq!(parse_section_header("[Initial Value]", 1).unwrap(), Some(DslSection::InitialValues));
    assert_eq!(parse_section_header("[Derived Scalars]", 1).unwrap(), Some(DslSection::Transforms));
    assert_eq!(parse_section_header("Y = A * X", 1).unwrap(), None);
}

#[test]
fn ln_dd_and_bessel_y_handle_subnormal_and_non_positive_inputs() {
    let consts = bessel_dd_consts();
    for bad in [0.0, -0.0, -1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(ln_dd(bad, consts).is_none(), "ln_dd({bad:?}) must return None");
    }

    let min_subnormal = f64::from_bits(1);
    let ln_sub = ln_dd(min_subnormal, consts).expect("positive subnormal must have finite ln_dd");
    assert!((ln_sub.to_f64() - min_subnormal.ln()).abs() <= 1e-12 * min_subnormal.ln().abs());

    // Y0(5e-324) ~= (2/pi) * (ln(x/2) + gamma) ~= -474.6; must not hang or panic.
    let y0 = bessel_y0(min_subnormal).expect("Y0(min_subnormal) is finite");
    let expected_y0 = core::f64::consts::FRAC_2_PI * (min_subnormal.ln() - core::f64::consts::LN_2 + core::f64::consts::EULER_GAMMA);
    assert!((y0 - expected_y0).abs() <= 1e-12 * expected_y0.abs());
    assert_eq!(bessel_yn(0, min_subnormal), Some(y0));

    // Y1(5e-324) ~= -2/(pi*x) overflows f64 -> clean None, no hang/panic.
    assert!(bessel_y1(min_subnormal).is_none());
    assert!(bessel_yn(1, min_subnormal).is_none());
    assert!(bessel_yn(2, min_subnormal).is_none());

    // Via compiled DSL VM as well.
    let m0 = CompiledDslModel::compile("y0_sub", "Y = y0(X)").unwrap();
    let eval_y0 = m0.eval(&[min_subnormal], &[], 0).expect("DSL y0(5e-324) should succeed");
    assert!((eval_y0 - expected_y0).abs() <= 1e-12 * expected_y0.abs());

    let m1 = CompiledDslModel::compile("y1_sub", "Y = y1(X)").unwrap();
    assert_eq!(m1.eval(&[min_subnormal], &[], 0), None);
}

#[test]
fn hyp2f1_near_one_small_positive_b_or_c_minus_b_matches_math_oracle() {
    // Near-integer c - a - b with 1e-12 < |d - round(d)| <= 1e-4 and z > 0.5 routes through
    // hyp2f1_near_one_euler_or_shift_counted. Small min(b, c - b) must shift rather than truncate.
    let cases = [
        (0.999_91, 1e-4, 1.0, 0.8),
        (0.999_01, 1e-3, 1.0, 0.8),
        (0.990_01, 1e-2, 1.0, 0.8),
        (1e-5, 0.5, 0.5 + 1e-4, 0.8),
        (1e-5, 0.5, 0.5 + 1e-3, 0.75),
        (1e-5, 0.5, 0.5 + 1e-2, 0.9),
    ];
    for (a, b, c, z) in cases {
        let (got, _) = hyp2f1_counted(a, b, c, z, 200_000);
        let got = got.unwrap_or_else(|| panic!("hyp2f1_counted({a}, {b}, {c}, {z}) returned None"));
        let expected = curvebook_math::special::hyp2f1(a, b, c, z)
            .unwrap_or_else(|e| panic!("math::hyp2f1({a}, {b}, {c}, {z}) failed: {e:?}"));
        let rel = (got - expected).abs() / expected.abs().max(1e-300);
        assert!(rel <= 1e-9, "hyp2f1({a}, {b}, {c}, {z}): got={got}, expected={expected}, rel={rel:.3e}");
    }
}
