//! Native `.curvebook` / `.cbtemplate` archive serialization, delimited tabular (CSV/TSV)
//! import/export, `ImportLinkSpec` pipeline execution, tidy `ResultSheet` exports, and
//! clean-room `.pzfx` / `.prism` adapters.
//!
//! Layer L3 file-format crate. Governing spec: `docs/file-formats.md` and
//! `docs/implementation/data-tables-and-transforms.md`.
#![forbid(unsafe_code)]
#![doc(test(attr(forbid(unsafe_code))))]
#![deny(clippy::indexing_slicing)]

pub use curvebook_format_core::{archive, csv, error, export_preflight, image_asset, preamble, thumbnail, xml, zip};
pub use curvebook_format_xlsx::{ooxml, xlsx};

pub mod export;
pub mod plate;
pub use curvebook_format_archive as prism;
pub use curvebook_format_pzfx as pzfx;
pub mod recovery;
pub mod registry;
pub mod schemas;
pub mod versioned;
pub mod virtual_workspace;

pub use archive::{
    ArchiveKind, ArchiveManifest, AssetManifestEntry, MAX_ARCHIVE_ENTRY_BYTES, MAX_ARCHIVE_FILE_BYTES, MAX_ARCHIVE_UNCOMPRESSED_BYTES,
    MAX_EXTERNAL_ARCHIVE_FILE_BYTES, MAX_MANIFEST_BYTES, MAX_TEMPLATE_CATEGORY_BYTES, MAX_TEMPLATE_DESCRIPTION_BYTES, MAX_TEMPLATE_HELP_TOPIC_BYTES,
    MAX_TEMPLATE_INSTRUCTIONS_BYTES, SheetManifestEntry, TemplateMetadata, UnpackedSaveOutcome, capture_unpacked_project_fingerprint,
    capture_unpacked_project_fingerprint_in, detect_dependency_cycles, ensure_existing_archive_not_newer, ensure_existing_archive_not_newer_bytes,
    ensure_existing_unpacked_dir_not_newer, ensure_existing_unpacked_dir_not_newer_in, instantiate_template_bytes,
    instantiate_template_bytes_with_warnings, is_unpacked_project_dir, is_unpacked_project_dir_in, migrate_document_json, native_archive_zip_limits,
    open_archive_bytes, open_archive_bytes_with_limits, open_archive_bytes_with_limits_and_warnings, open_archive_bytes_with_warnings,
    open_project_bytes, open_project_bytes_with_warnings, open_project_file, open_project_file_with_warnings, open_project_unpacked_dir,
    open_project_unpacked_dir_in, open_project_unpacked_dir_in_with_warnings, open_project_unpacked_dir_in_with_warnings_and_bytes,
    open_project_unpacked_dir_with_warnings, open_project_unpacked_dir_with_warnings_and_bytes, open_template_bytes,
    open_template_bytes_with_metadata, open_template_bytes_with_warnings, open_template_file, open_template_file_with_metadata,
    open_template_file_with_warnings, peek_template_metadata_bytes, sanitize_circular_hooks, save_project_bytes, save_project_bytes_with_preview,
    save_project_file, save_project_file_with_preview, save_project_unpacked_dir, save_project_unpacked_dir_guarded, save_project_unpacked_dir_in,
    save_project_unpacked_dir_in_guarded, save_project_unpacked_dir_in_with_hook, save_recovery_snapshot_bytes, save_template_bytes,
    save_template_bytes_with_metadata, save_template_bytes_with_preview, save_template_file, save_template_file_with_metadata,
    strip_project_data_for_template, validate_project_document, validate_project_document_skip_checkpoints,
    validate_project_document_skip_checkpoints_and_image_assets, validate_project_document_with_flags, validate_template_metadata,
    validate_template_metadata_with_mode,
};
pub use csv::{
    CsvFilteredImportSpec, CsvMultiImportResult, CsvOptions, ExcludedExportMode, MAX_CSV_FILE_BYTES, XTimeUnit, collapse_merged_header_rows,
    collect_xy_temporal_x_warnings, convert_xy_time_x_cells, count_excluded_cells, decode_delimited_text_bytes, export_datasheet_to_csv,
    export_datasheet_to_csv_with_neutralization, format_cell_grid_delimited, format_cell_token, format_csv_field, import_csv_sheets_with_filter,
    import_csv_sheets_with_filter_and_roles, import_csv_to_datasheet, import_csv_to_datasheet_with_x_mode, parse_cell_token, parse_delimited_records,
    write_delimited_records,
};
pub use error::{
    BoundedImportWarnings, FormatError, FormulaCellCounts, ImportReport, ImportWarning, ImportWarningKind, MAX_IMPORT_WARNINGS, cap_import_warnings,
};
pub use export::{
    ResultSheetExportJson, ensure_result_sheet_csv_exportable, export_result_sheet_json, export_result_sheet_tidy_csv,
    export_result_sheet_tidy_csv_for_analysis, export_result_sheet_tidy_csv_with_neutralization, export_result_tab_csv,
    export_result_tab_csv_with_neutralization, result_sheet_export_warning, try_export_result_sheet_tidy_csv,
    try_export_result_sheet_tidy_csv_with_warnings, try_export_result_sheet_tidy_csv_with_warnings_and_neutralization, try_export_result_tab_csv,
    try_export_result_tab_csv_with_warnings, try_export_result_tab_csv_with_warnings_and_neutralization,
};
pub use export_preflight::{ExportDroppedGroup, ExportDroppedKind, ExportPreflight};
pub use image_asset::{ingest_image_asset, validate_image_asset};
pub use ooxml::{
    DocxDocumentInput, DocxExportOptions, DocxItem, DocxTable, DocxTextRun, EMU_PER_INCH, EMU_PER_POINT, MAX_OOXML_MEDIA_BYTES,
    MAX_OOXML_OUTPUT_BYTES, MAX_OOXML_PARTS, OoxmlFigure, OoxmlFigureImage, OoxmlVectorFormat, PptxExportOptions, PptxSlide, PptxSlideSize,
    export_docx_bytes, export_pptx_bytes,
};
pub use plate::{
    CURRENT_PLATE_MAP_VERSION, MAX_PLATE_MAP_FILE_BYTES, PLATE_MAP_EXTENSION, PlateMapFile, load_cbplate_file, parse_cbplate_json, save_cbplate_file,
    serialize_cbplate_json,
};
pub use preamble::{PreambleInfo, build_preamble_info_sheet, extract_preamble_info, parse_preamble_constant_value, try_parse_preamble_kv};
pub use prism::{
    ANALYSIS_MAPPINGS, AnalysisDesignKey, AnalysisMappingRow, AnalysisVerificationStatus, ArchiveExportReport, CACHED_PAIRWISE_LINKS,
    CACHED_SCALAR_LINKS, CachedAnalysisReference, CachedBound, CachedPairwiseLink, CachedPairwiseRef, CachedResultDiagnostic, CachedScalarDiff,
    CachedScalarLink, CachedScalarRef, CachedTransformTable, CorpusDesignEvidence, CrosswalkComparison, DesignTail, ExternalDataSetPositions,
    ImportedAnalysisFallback, MAX_EXTERNAL_INDEX_SHEET_ATTRS, MAX_EXTERNAL_INDEX_SHEET_REFS, MIN_VERIFIED_DESIGN_AGREEMENT_DEN,
    MIN_VERIFIED_DESIGN_AGREEMENT_NUM, MIN_VERIFIED_DESIGN_ANALYSES, MIN_VERIFIED_DESIGN_SOURCES, PromotedAnalysisRef, REBUILT_GRAPH_WARNING_LABEL,
    TranslatedAnalysis, VERIFIED_ANALYSIS_DESIGNS, VerifiedAnalysisDesign, cached_values_for_link, check_control_in_selection,
    check_source_sheet_option_compatibility, compare_recomputed_against_cached_results, compare_recomputed_against_reference,
    compare_recomputed_transform_against_cached_table, count_analyzable_finite_cells, export_prism_bytes, extract_analysis_design_key,
    extract_cached_analysis_reference, extract_cached_analysis_reference_with_params, find_analysis_mapping, find_verified_analysis_design,
    import_prism_bytes, import_prism_bytes_with_limits, load_cached_transform_table, preflight_archive_export, primary_input_data_sheet_uid,
    resolve_selected_data_sets, translate_analysis_parameters,
};
pub use pzfx::export_pzfx_file;
pub use pzfx::{
    BINARY_PZF_MAGIC, BINARY_PZF_UNSUPPORTED_MESSAGE, PZFX_FEATURE_CORPUS_COVERAGE, PZFX_ROOT_ELEMENT, PzfxDataLayerDiff, PzfxDataLayerDifference,
    PzfxDroppedGroup, PzfxDroppedKind, PzfxExportPreflight, PzfxExportReport, PzfxExportWarning, PzfxExportWarningKind, PzfxFeatureCoverageRow,
    PzfxFeatureCoverageStatus, binary_pzf_unsupported_error, compare_pzfx_data_layer, export_pzfx_bytes, import_pzfx_bytes, import_pzfx_str,
    is_binary_pzf_bytes, lookup_pzfx_feature_coverage, preflight_pzfx_export,
};
pub use recovery::DirectoryJournalBackend;
pub use recovery::{
    ActiveJournalLease, CURRENT_JOURNAL_VERSION, CURRENT_LOCK_VERSION, CheckpointOutcome, CrashRecoveryJournal, IsolatedJournalOpen,
    JOURNAL_FILE_NAME, JournalBackend, JournalLockLease, JournalOpRecord, JournalRecoveryWarning, LOCKFILE_NAME, MemoryJournalBackend,
    RecoveryReport, RecoveryRootScan, SNAPSHOT_FILE_NAME, SnapshotPublishOutcome, canonicalize_document_path_string, compute_record_crc32,
    find_concurrent_document_leases, is_isolated_journal_dir_name, is_lease_contention_error, open_or_fallback_isolated_dir, scan_recovery_root,
};
pub use registry::{
    DESC_DOCX, DESC_JPG, DESC_PLATE_MAP, DESC_PPTX, ExportOptions, ExportSource, Exporter, FormatDescriptor, FormatKind, FormatRegistry,
    ImportOptions, ImportPayload, Importer,
};
pub use schemas::{
    all_persisted_schemas, archive_manifest_schema, batch_v1_schema, document_schema, journal_record_schema, plate_map_schema, preferences_schema,
};
pub use versioned::{
    BATCH_SCHEMA_V1, CURRENT_PREFERENCES_VERSION, MAX_PREFERENCES_FILE_BYTES, PreferencesFile, VersionStep, load_preferences_file,
    normalize_batch_manifest_v1, normalize_batch_manifest_v1_with_warnings, normalize_command_params_in_place, parse_preferences_json,
    save_preferences_file, upgrade, validate_batch_manifest_version,
};
pub use virtual_workspace::VirtualWorkspaceFolder;
pub use xlsx::{
    XlsxDefinedNameInfo, XlsxExtractOptions, XlsxExtractedGrid, XlsxImportOptions, XlsxSheetInfo, XlsxTableInfo, XlsxWorkbookTargets,
    extract_xlsx_typed_grid, import_xlsx_bytes, import_xlsx_bytes_preview_with_options, import_xlsx_bytes_with_options, inspect_xlsx_targets,
    list_xlsx_sheets,
};
pub use xml::{
    MAX_XML_BYTES, MAX_XML_DEPTH, MAX_XML_DOM_BYTES, MAX_XML_NODES, MAX_XML_OPAQUE_BYTES, MAX_XML_OPAQUE_DOM_BYTES, MAX_XML_OPAQUE_NODES, ParsedXml,
    SkippedOpaqueElement, XmlElement, XmlEncoding, XmlLimits, XmlNode, XmlParseOptions, XmlWriter, decode_windows_1252_lossy, decode_xml_entities,
    detect_xml_encoding, extract_xml_decl_encoding, find_xml_tag_end, local_name, parse_xml, parse_xml_bytes, parse_xml_bytes_with_options,
    parse_xml_with_limits, parse_xml_with_options,
};
pub use zip::{
    MAX_ZIP_ENTRIES, MAX_ZIP_ENTRY_BYTES, MAX_ZIP_UNCOMPRESSED_BYTES, ZipArchive, ZipEntryClass, ZipEntryInfo, ZipIndex, ZipLimits, ZipReadOptions,
    ZipWriter, classify_zip_entry_name, decode_cp437, sanitize_zip_path, sanitize_zip_path_with_options,
};

pub use curvebook_format_core::{EXTENSION, TEMPLATE_EXTENSION};

#[cfg(test)]
mod tests {
    use super::{EXTENSION, TEMPLATE_EXTENSION};

    #[test]
    fn native_extensions_are_non_empty() {
        assert_eq!(EXTENSION, "curvebook");
        assert_eq!(TEMPLATE_EXTENSION, "cbtemplate");
    }
}
