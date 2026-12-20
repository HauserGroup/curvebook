//! Declarative per-[`AnalysisKind`](super::AnalysisKind) metadata table and exhaustive compile-time dispatch guards.
//!
//! [`ALL_ANALYSIS_DESCRIPTORS`] centralizes routing, domain ownership, table compatibility,
//! engine shorthand aliases, canonical parameter keys, UI categorization, and documentation-site
//! anchors in one pure L1 table. [`AnalysisKindId::from_kind`] and [`AnalysisKindId::descriptor`]
//! match exhaustively with zero wildcards so adding a new [`AnalysisKind`](super::AnalysisKind) variant fails to compile
//! until its descriptor record is registered here.

mod lookup;
mod table;
mod table_advanced;
mod table_core;
mod types;

pub use lookup::{
    all_analysis_descriptors, default_analysis_kind_id_for_table, descriptor_by_serde_variant, descriptor_by_shorthand, descriptor_by_slug,
    descriptor_by_ui_catalog_id, descriptor_for_id, descriptor_for_kind, resolve_analysis_descriptor,
};
pub use table::ALL_ANALYSIS_DESCRIPTORS;
pub use types::{AnalysisDomainKind, AnalysisKindDescriptor, AnalysisKindId, AnalysisRecomputeStrategy, AnalysisUiCategory};
