//! Core archive, delimited tabular (CSV/TSV), XML, ZIP, image-asset, embedded thumbnail,
//! and diagnostic primitives for `curvebook-format`.
//!
//! Layer L3 core format crate. Governing spec: `docs/file-formats.md`.
#![forbid(unsafe_code)]
#![doc(test(attr(forbid(unsafe_code))))]
#![deny(clippy::indexing_slicing)]

pub mod archive;
pub mod csv;
pub mod error;
pub mod export_preflight;
pub mod image_asset;
pub mod import_common;
pub mod preamble;
pub mod richtext;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
pub mod thumbnail;
pub mod xml;
pub mod zip;

pub use archive::{
    ArchiveKind, ArchiveManifest, AssetManifestEntry, MAX_ARCHIVE_ENTRY_BYTES, MAX_ARCHIVE_FILE_BYTES, MAX_ARCHIVE_UNCOMPRESSED_BYTES,
    MAX_EXTERNAL_ARCHIVE_FILE_BYTES, MAX_MANIFEST_BYTES, MAX_TEMPLATE_CATEGORY_BYTES, MAX_TEMPLATE_DESCRIPTION_BYTES, MAX_TEMPLATE_HELP_TOPIC_BYTES,
    MAX_TEMPLATE_INSTRUCTIONS_BYTES, SheetManifestEntry, TemplateMetadata, VersionStep, detect_dependency_cycles, ensure_existing_archive_not_newer,
    ensure_existing_archive_not_newer_bytes, ensure_existing_unpacked_dir_not_newer, ensure_existing_unpacked_dir_not_newer_in,
    instantiate_template_bytes, instantiate_template_bytes_with_warnings, is_unpacked_project_dir, is_unpacked_project_dir_in, migrate_document_json,
    native_archive_zip_limits, open_archive_bytes, open_archive_bytes_with_limits, open_archive_bytes_with_limits_and_warnings,
    open_archive_bytes_with_warnings, open_project_bytes, open_project_bytes_with_warnings, open_project_file, open_project_file_with_warnings,
    open_project_unpacked_dir, open_project_unpacked_dir_in, open_project_unpacked_dir_in_with_warnings,
    open_project_unpacked_dir_in_with_warnings_and_bytes, open_project_unpacked_dir_with_warnings, open_project_unpacked_dir_with_warnings_and_bytes,
    open_template_bytes, open_template_bytes_with_metadata, open_template_bytes_with_warnings, open_template_file, open_template_file_with_metadata,
    open_template_file_with_warnings, peek_template_metadata_bytes, sanitize_circular_hooks, save_project_bytes, save_project_bytes_with_preview,
    save_project_file, save_project_file_with_preview, save_project_unpacked_dir, save_project_unpacked_dir_in,
    save_project_unpacked_dir_in_with_hook, save_recovery_snapshot_bytes, save_template_bytes, save_template_bytes_with_metadata,
    save_template_bytes_with_preview, save_template_file, save_template_file_with_metadata, strip_project_data_for_template, upgrade,
    validate_project_document, validate_project_document_skip_checkpoints, validate_project_document_skip_checkpoints_and_image_assets,
    validate_project_document_with_flags, validate_template_metadata, validate_template_metadata_with_mode,
};
pub use csv::{
    CsvFilteredImportSpec, CsvMultiImportResult, CsvOptions, ExcludedExportMode, MAX_CSV_FILE_BYTES, XTimeUnit, collapse_merged_header_rows,
    collect_xy_temporal_x_warnings, convert_xy_time_x_cells, count_excluded_cells, decode_delimited_text_bytes, export_datasheet_to_csv,
    export_datasheet_to_csv_with_neutralization, format_cell_grid_delimited, format_cell_token, format_csv_field, import_csv_sheets_with_filter,
    import_csv_sheets_with_filter_and_roles, import_csv_to_datasheet, import_csv_to_datasheet_with_x_mode, parse_cell_token, parse_delimited_records,
    write_delimited_records,
};
pub use error::{
    BoundedImportWarnings, CachedAnalysisReference, CachedBound, CachedPairwiseRef, CachedScalarRef, CrosswalkComparison, FormatError,
    FormulaCellCounts, ImportReport, ImportWarning, ImportWarningKind, ImportedAnalysisFallback, MAX_IMPORT_WARNINGS, PromotedAnalysisRef,
    cap_import_warnings,
};
pub use export_preflight::{ExportDroppedGroup, ExportDroppedKind, ExportPreflight};
pub use image_asset::{ingest_image_asset, validate_image_asset};
pub use preamble::{PreambleInfo, build_preamble_info_sheet, extract_preamble_info, parse_preamble_constant_value, try_parse_preamble_kv};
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

/// Canonical file extension for native CurveBook project archives.
pub const EXTENSION: &str = "curvebook";

/// Canonical file extension for CurveBook project templates.
pub const TEMPLATE_EXTENSION: &str = "cbtemplate";

#[cfg(test)]
mod tests {
    use super::{EXTENSION, TEMPLATE_EXTENSION};

    #[test]
    fn native_extensions_are_non_empty() {
        assert_eq!(EXTENSION, "curvebook");
        assert_eq!(TEMPLATE_EXTENSION, "cbtemplate");
    }
}
