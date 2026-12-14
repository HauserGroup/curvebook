//! Dialect-profile conformance checks, synthetic writer suite, engine/fidelity pipeline,
//! and `--strict` regression gates for `cargo xtask interop-corpus`.

mod diagnostics;
mod fidelity;
mod pipeline;
mod profile;
mod synthetic;

pub(super) use pipeline::{
    PipelineFileInput, PipelineRunOutputs, fold_archive_observation, fold_pzfx_observation, run_engine_pipeline_for_file,
    seed_analysis_mapping_diagnostics,
};
pub use pipeline::{PzfxConformanceSummary, candidate_from_pzfx_observation, classify_pzfx_diff_location};
#[cfg(test)]
pub(super) use pipeline::{format_error_subclass, is_documented_safety_cap_error};
pub use profile::{
    CandidateStructure, ConformanceReport, DeclaredCoverage, DialectProfile, DialectProfileBuilder, EXCLUSION_LIST, FeatureOutcome, FeatureSupport,
    OrderSupport, ProfileExclusion, StaticFeatureCoverage, check_conformance, check_conformance_with_warned_gaps, exclusion_reason,
    verify_static_coverage_table,
};
#[cfg(test)]
pub(super) use synthetic::check_verified_design_gates;
pub(super) use synthetic::{enforce_strict_gates, evaluate_pzfx_corpus_conformance};
