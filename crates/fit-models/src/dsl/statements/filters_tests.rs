use super::*;
use crate::dsl::ast::UnaryOp;

#[test]
fn ode_derivative_lhs_uses_t_axis_matches_t_variants_only() {
    assert!(!OdeDerivativeLhs::DyDx.uses_t_axis());
    assert!(OdeDerivativeLhs::DyDt.uses_t_axis());
    assert!(!OdeDerivativeLhs::YPrime { uses_t_axis: false }.uses_t_axis());
    assert!(OdeDerivativeLhs::YPrime { uses_t_axis: true }.uses_t_axis());
}

#[test]
fn expr_ast_nodes_counts_every_expression_variant() {
    assert_eq!(expr_ast_nodes(&Expr::Num(1.0)), 1);
    assert_eq!(expr_ast_nodes(&Expr::Ident("X".to_owned())), 1);

    let unary = Expr::Unary { op: UnaryOp::Neg, rhs: Box::new(Expr::Num(2.0)) };
    assert_eq!(expr_ast_nodes(&unary), 2);

    let binary = Expr::Binary { op: BinaryOp::Add, lhs: Box::new(Expr::Num(1.0)), rhs: Box::new(Expr::Ident("X".to_owned())) };
    assert_eq!(expr_ast_nodes(&binary), 3);

    let call = Expr::Call { name: "f".to_owned(), args: vec![Expr::Num(1.0), Expr::Num(2.0)] };
    assert_eq!(expr_ast_nodes(&call), 3);

    let cond = Expr::If { cond: Box::new(Expr::Num(1.0)), then_br: Box::new(Expr::Num(2.0)), else_br: Box::new(Expr::Num(3.0)) };
    assert_eq!(expr_ast_nodes(&cond), 4);
}

#[test]
fn eq_item_line_no_ast_node_count_and_is_target_for_mode() {
    let three_node = || Expr::Binary { op: BinaryOp::Add, lhs: Box::new(Expr::Num(1.0)), rhs: Box::new(Expr::Ident("X".to_owned())) };
    let items = [
        (EqItem::Local { filter: DatasetFilter::Any, name: "u".to_owned(), rhs: three_node(), line_no: 11 }, false, false),
        (EqItem::TargetExplicit { filter: DatasetFilter::Any, expr: three_node(), line_no: 22 }, false, true),
        (EqItem::TargetImplicitDiff { filter: DatasetFilter::Any, diff: three_node(), line_no: 33 }, false, true),
        (EqItem::TargetBare { filter: DatasetFilter::Any, expr: three_node(), line_no: 44 }, false, true),
        (EqItem::TargetOde { filter: DatasetFilter::Any, rhs: three_node(), line_no: 55 }, true, false),
        (EqItem::OdeInit { filter: DatasetFilter::Any, t0: 0.0, rhs: three_node(), line_no: 66 }, false, false),
    ];

    let expected_lines = [11, 22, 33, 44, 55, 66];
    for ((item, target_in_ode, target_in_non_ode), expected_line) in items.iter().zip(expected_lines) {
        assert_eq!(item.line_no(), expected_line);
        assert_eq!(item.ast_node_count(), 3);
        assert_eq!(item.is_target_for_mode(true), *target_in_ode);
        assert_eq!(item.is_target_for_mode(false), *target_in_non_ode);
    }
}
