//! Clean-room `.prism` ZIP container importer, analysis translator, preview ingestor, and
//! data-only structural writer.
//!
//! Architecture:
//! - [`schema`]: external ID-indexed JSON models, whole-segment archive ID resolution,
//!   polymorphic rich-text conversion, strict ISO-8601 date parsing, and color parsing.
//! - [`import`]: lazy [`curvebook_format_core::zip::ZipIndex`] loader with dialect routing across CurveBook-native
//!   embedded `document.json`, external ID-indexed `.prism` archives (headerless CSVs with
//!   corpus-verified column ordering), and legacy generic `manifest.json`/CSV archives.
//! - [`analyses`]: 3-hop `preferredResultSheet` imported-result ingestion, data-driven
//!   [`ANALYSIS_MAPPINGS`] table with textbook justifications and verification status, and
//!   cached-vs-recomputed diagnostic comparison helpers.
//! - [`graphs`] & [`layouts`]: basic editable graph reconstruction from `inputDataSets` +
//!   `floatingNotes` text annotations (without decoding `data.bin`), raster `preview.png` /
//!   `media/*` asset ingestion, and structured `UnsupportedGraphOrLayout` warnings.
//! - [`export`]: deterministic data-only `.prism` structural writer ([`export_prism_bytes`] and
//!   [`preflight_archive_export`]): writes all eight data-table archetypes, linked info sheets,
//!   and data-sheet floating notes without optional `.dt` digests or proprietary binary
//!   graph/layout blobs, while reporting dropped analyses, graphs, and layouts explicitly.
#![forbid(unsafe_code)]
#![doc(test(attr(forbid(unsafe_code))))]
#![deny(clippy::indexing_slicing)]

pub mod analyses;
pub mod export;
pub mod graphs;
pub mod import;
pub mod layouts;
pub mod schema;
pub(crate) mod schema_meta;
mod schema_richtext;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;

pub use analyses::{
    ANALYSIS_MAPPINGS, AnalysisDesignKey, AnalysisMappingRow, AnalysisVerificationStatus, CACHED_PAIRWISE_LINKS, CACHED_SCALAR_LINKS,
    CachedAnalysisReference, CachedBound, CachedPairwiseLink, CachedPairwiseRef, CachedResultDiagnostic, CachedScalarDiff, CachedScalarLink,
    CachedScalarRef, CachedTransformTable, CorpusDesignEvidence, CrosswalkComparison, DesignTail, ExternalDataSetPositions, ImportedAnalysisFallback,
    MIN_VERIFIED_DESIGN_AGREEMENT_DEN, MIN_VERIFIED_DESIGN_AGREEMENT_NUM, MIN_VERIFIED_DESIGN_ANALYSES, MIN_VERIFIED_DESIGN_SOURCES,
    PromotedAnalysisRef, TranslatedAnalysis, VERIFIED_ANALYSIS_DESIGNS, VerifiedAnalysisDesign, cached_values_for_link, check_control_in_selection,
    check_source_sheet_option_compatibility, compare_recomputed_against_cached_results, compare_recomputed_against_reference,
    compare_recomputed_transform_against_cached_table, count_analyzable_finite_cells, extract_analysis_design_key, extract_cached_analysis_reference,
    extract_cached_analysis_reference_with_params, find_analysis_mapping, find_verified_analysis_design, load_cached_transform_table,
    primary_input_data_sheet_uid, resolve_selected_data_sets, translate_analysis_parameters,
};
pub use export::{ArchiveExportReport, export_prism_bytes, preflight_archive_export};
pub use graphs::REBUILT_GRAPH_WARNING_LABEL;
pub use import::{MAX_PROJECT_CELLS, import_prism_bytes, import_prism_bytes_with_limits};
pub use schema::{
    ArchiveIdIndex, ExternalDocumentDialect, IdLookup, MAX_EXTERNAL_INDEX_SHEET_ATTRS, MAX_EXTERNAL_INDEX_SHEET_REFS, parse_archive_color,
    parse_rich_text_value, parse_row_index_ranges, parse_strict_iso8601_date,
};
