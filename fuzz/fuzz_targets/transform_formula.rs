#![no_main]

use std::sync::OnceLock;

use curvebook_doc::{DataSheet, SubcolumnMode, TableKind};
use curvebook_format::{CsvOptions, import_csv_to_datasheet};
use curvebook_transform_formula::{FormulaEvalBudget, ScalarEnv, TableEvalContext, eval_column_expr_with_budget, parse_formula};
use libfuzzer_sys::fuzz_target;

static SAMPLE_SHEET: OnceLock<Option<DataSheet>> = OnceLock::new();

fn sample_sheet() -> Option<&'static DataSheet> {
    SAMPLE_SHEET
        .get_or_init(|| {
            let csv = "X,Y,A,B\n1.0,10.0,1.0,0.0\n2.5,20.0,*2.0,\n4.0,30.0,3.0,5.0\n8.0,40.0,4.0,-1.5\n";
            import_csv_to_datasheet("fuzz-sheet", "Fuzz", csv, TableKind::Xy, SubcolumnMode::Single, &CsvOptions::default()).ok()
        })
        .as_ref()
}

fuzz_target!(|data: &[u8]| {
    if let Ok(src) = std::str::from_utf8(data)
        && let Ok(expr) = parse_formula(src)
    {
        let env = ScalarEnv { bindings: vec![("X", 2.5), ("Y", 10.0), ("A", 1.0), ("B", 0.0)], info_sheet: None };
        let mut scalar_budget = FormulaEvalBudget::default();
        let _ = eval_column_expr_with_budget(&expr, &env, None, &mut scalar_budget);

        if let Some(sheet) = sample_sheet() {
            let table_ctx = TableEvalContext::new(sheet, None);
            let mut table_budget = FormulaEvalBudget::default();
            let _ = eval_column_expr_with_budget(&expr, &table_ctx, None, &mut table_budget);
        }
    }
});
