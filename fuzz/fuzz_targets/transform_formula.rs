#![no_main]

use curvebook_transform_formula::{FormulaEvalBudget, ScalarEnv, eval_column_expr_with_budget, parse_formula};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(src) = std::str::from_utf8(data)
        && let Ok(expr) = parse_formula(src)
    {
        let env = ScalarEnv { bindings: vec![("X", 2.5), ("Y", 10.0), ("A", 1.0), ("B", 0.0)], info_sheet: None };
        let mut budget = FormulaEvalBudget::default();
        let _ = eval_column_expr_with_budget(&expr, &env, None, &mut budget);
    }
});
