//! Shared fixture builders, spec constructors, and result assertion helpers for
//! `curvebook-stats-power` integration tests.
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use curvebook_doc::{AnalysisKind, DataSheet, ResultSheet};
use curvebook_stats_power::{StatsError, run_power_analysis_sheet};

pub use curvebook_testkit::assert_close;
pub use curvebook_testkit::stats_fixtures::*;

pub fn run_kind(sheet: &DataSheet, kind: AnalysisKind) -> Result<ResultSheet, StatsError> {
    run_power_analysis_sheet(sheet, &spec_for("res", sheet.id.as_str(), kind))
}
