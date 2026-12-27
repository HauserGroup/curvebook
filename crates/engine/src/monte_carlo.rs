//! Engine L5 facade over [`curvebook_monte_carlo`].

use std::sync::atomic::AtomicBool;

use curvebook_doc::{DataSheet, ErrorCode, ProjectDocument, ResultSheet};
pub use curvebook_monte_carlo::{
    MAX_MC_ANALYZABLE_ROWS, MAX_MC_CHAIN_SHEETS, MAX_MC_HIT_RULES, MAX_MC_PREVIEW_ROWS, MAX_MC_SAMPLE_BYTES, MAX_MC_TOTAL_CHAIN_EVALS,
    MAX_MC_TOTAL_SAMPLES, MAX_MC_TRACKED_SCALARS, MonteCarloExecError, MonteCarloSheetError, derive_iteration_seed, run_monte_carlo_with_executor,
};

use crate::dag;

/// Execute a [`curvebook_doc::MonteCarloSpec`] analysis sheet against `doc` and `source_ds`,
/// delegating downstream sheet recomputation to [`crate::dag::recompute_result_sheet_by_id`].
pub(crate) fn execute_monte_carlo_analysis(
    doc: &ProjectDocument,
    existing: &ResultSheet,
    source_ds: &DataSheet,
    cancelled: Option<&AtomicBool>,
) -> Result<ResultSheet, MonteCarloExecError> {
    run_monte_carlo_with_executor(doc, existing, source_ds, cancelled, |scratch, cid, cancel| {
        dag::recompute_result_sheet_by_id(scratch, cid, cancel).map_err(|err| {
            if err.code == ErrorCode::Cancelled {
                MonteCarloSheetError::Cancelled(err.to_string())
            } else {
                MonteCarloSheetError::Failed(err.to_string())
            }
        })
    })
}
