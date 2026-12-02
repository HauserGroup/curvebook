//! Aggregate reporting, diagnostic summary types, and gitignored observation ledger emission.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use curvebook_platform::write_atomic;
use serde_json::{Map, Value, json};

use super::conformance::{DialectProfile, PzfxConformanceSummary};
use super::observe::{CvDiagnosticStats, HighLowOffsetProbe, SizeDistribution};
use super::{MIN_ARCHIVE_GATE_FILES, MIN_ARCHIVE_GATE_MAJOR_VERSIONS};

#[derive(Debug, Clone, Default)]
pub struct DesignVariantDiagnostic {
    pub design_key: Option<curvebook_format::AnalysisDesignKey>,
    pub translated_blocked: usize,
    pub recomputed_ok: usize,
    pub recomputed_failed: usize,
    pub recompute_panics: usize,
    pub cached_uncompared: usize,
    pub analyses_compared: usize,
    pub analyses_fully_agreed: usize,
    pub pairwise_compared: usize,
    pub pairwise_agreed: usize,
    pub source_records_compared: BTreeSet<String>,
    pub disagreed_scalar_keys: BTreeMap<String, usize>,
}

impl DesignVariantDiagnostic {
    pub(super) fn to_json(&self) -> Value {
        json!({
            "translated_blocked": self.translated_blocked,
            "recomputed_ok": self.recomputed_ok,
            "recomputed_failed": self.recomputed_failed,
            "recompute_panics": self.recompute_panics,
            "cached_uncompared": self.cached_uncompared,
            "analyses_compared": self.analyses_compared,
            "analyses_fully_agreed": self.analyses_fully_agreed,
            "distinct_source_records": self.source_records_compared.len(),
            "pairwise_compared": self.pairwise_compared,
            "pairwise_agreed": self.pairwise_agreed,
            "disagreed_scalar_keys": self.disagreed_scalar_keys,
        })
    }
}

/// Aggregate Step 7 cached-vs-recomputed diagnostic summary for one external `.prism` `analysisClass`.
#[derive(Debug, Clone, Default)]
pub struct AnalysisClassDiagnosticSummary {
    pub mapping_status: String,
    pub curvebook_kind: String,
    pub analyses_observed: usize,
    pub translated_clean: usize,
    pub translated_blocked: usize,
    pub blocking_reason_classes: BTreeMap<String, usize>,
    pub incompatible_or_unresolved_source: usize,
    pub recomputed_ok: usize,
    pub recomputed_failed: usize,
    pub recompute_panics: usize,
    pub cached_scalars_total: usize,
    pub recomputed_scalars_total: usize,
    pub scalars_compared: usize,
    pub scalars_agreed: usize,
    pub scalars_disagreed: usize,
    pub pairwise_compared: usize,
    pub pairwise_agreed: usize,
    pub disagreed_scalar_keys: BTreeMap<String, usize>,
    pub compared_scalar_keys: BTreeMap<String, usize>,
    /// Per canonical `AnalysisDesignKey` label: per-design agreement, pairwise, and source diversity counts.
    pub variants: BTreeMap<String, DesignVariantDiagnostic>,
}

macro_rules! json_obj {
    ($($k:literal : $v:expr),* $(,)?) => {{
        let mut map = Map::new();
        $(map.insert(String::from($k), json!($v));)*
        Value::Object(map)
    }};
}

impl AnalysisClassDiagnosticSummary {
    pub(super) fn variant_mut(&mut self, label: String, key: curvebook_format::AnalysisDesignKey) -> &mut DesignVariantDiagnostic {
        self.variants.entry(label).or_insert_with(|| DesignVariantDiagnostic { design_key: Some(key), ..DesignVariantDiagnostic::default() })
    }

    pub(super) fn to_json(&self) -> Value {
        json!({
            "mapping_status": self.mapping_status,
            "curvebook_kind": self.curvebook_kind,
            "analyses_observed": self.analyses_observed,
            "translated_clean": self.translated_clean,
            "translated_blocked": self.translated_blocked,
            "blocking_reason_classes": self.blocking_reason_classes,
            "incompatible_or_unresolved_source": self.incompatible_or_unresolved_source,
            "recomputed_ok": self.recomputed_ok,
            "recomputed_failed": self.recomputed_failed,
            "recompute_panics": self.recompute_panics,
            "cached_scalars_total": self.cached_scalars_total,
            "recomputed_scalars_total": self.recomputed_scalars_total,
            "scalars_compared": self.scalars_compared,
            "scalars_agreed": self.scalars_agreed,
            "scalars_disagreed": self.scalars_disagreed,
            "pairwise_compared": self.pairwise_compared,
            "pairwise_agreed": self.pairwise_agreed,
            "disagreed_scalar_keys": self.disagreed_scalar_keys,
            "compared_scalar_keys": self.compared_scalar_keys,
            "variants": self.variants.iter().map(|(k, v)| (k.clone(), v.to_json())).collect::<Map<String, Value>>(),
        })
    }
}

/// Aggregate CurveBook 7-step import/export/conformance/diagnostic metrics collected when compiled
/// with `docs-site`.
#[derive(Debug, Clone, Default)]
pub struct EnginePipelineSummary {
    pub enabled: bool,
    pub attempted: usize,
    pub import_ok: usize,
    pub import_err: usize,
    pub panics: usize,
    pub pzfx_import_ok: usize,
    pub pzfx_import_err: usize,
    pub pzfx_valid_import_err: usize,
    pub pzfx_known_corrupt_err: usize,
    pub pzfx_safety_cap_err: usize,
    pub pzfx_panics: usize,
    pub archive_import_ok: usize,
    pub archive_import_err: usize,
    pub archive_valid_import_err: usize,
    pub archive_known_corrupt_err: usize,
    pub archive_safety_cap_err: usize,
    pub archive_panics: usize,
    pub parse_failure_classes: BTreeMap<String, usize>,
    pub parse_failure_subclasses: BTreeMap<String, usize>,
    pub corrupt_file_classes: BTreeMap<String, usize>,
    pub safety_cap_refusal_classes: BTreeMap<String, usize>,
    pub warning_kinds: BTreeMap<String, usize>,
    pub dropped_sections: BTreeMap<String, usize>,
    pub archetypes: BTreeMap<String, usize>,
    pub subcolumn_modes: BTreeMap<String, usize>,
    pub engine_recalc_ok: usize,
    pub engine_recalc_err: usize,
    pub curvebook_roundtrip_ok: usize,
    pub curvebook_roundtrip_err: usize,
    pub curvebook_roundtrip_unexpected_err: usize,
    pub curvebook_roundtrip_safety_cap_err: usize,
    pub curvebook_roundtrip_err_classes: BTreeMap<String, usize>,
    pub curvebook_roundtrip_diffs: usize,
    pub pzfx_export_ok: usize,
    pub pzfx_export_err: usize,
    pub pzfx_export_panics: usize,
    pub pzfx_export_warning_kinds: BTreeMap<String, usize>,
    pub pzfx_export_dropped_kinds: BTreeMap<String, usize>,
    pub pzfx_export_insufficient_features: BTreeMap<String, usize>,
    pub pzfx_reimport_ok: usize,
    pub pzfx_reimport_err: usize,
    pub pzfx_reimport_err_classes: BTreeMap<String, usize>,
    pub pzfx_reimport_panics: usize,
    pub pzfx_reexport_identical: usize,
    pub pzfx_reexport_diff_files: usize,
    pub pzfx_reexport_diffs_total: usize,
    pub pzfx_reexport_tables_compared: usize,
    pub pzfx_reexport_cells_compared: usize,
    pub pzfx_reexport_info_sheets_compared: usize,
    pub pzfx_reexport_diff_classes: BTreeMap<String, usize>,
    pub pzfx_reexport_diff_subclasses: BTreeMap<String, usize>,
    pub archive_fidelity_files_checked: usize,
    pub archive_fidelity_tables_checked: usize,
    pub archive_fidelity_cells_checked: usize,
    pub archive_fidelity_tables_skipped_with_warning: usize,
    pub archive_fidelity_diff_files: usize,
    pub archive_fidelity_diffs_total: usize,
    pub archive_fidelity_diff_classes: BTreeMap<String, usize>,
    pub archive_graphs_rebuilt: usize,
    pub archive_graphs_rebuilt_files: usize,
    pub archive_graphs_rebuilt_by_kind: BTreeMap<String, usize>,
    pub archive_graph_annotations_imported: usize,
    pub archive_graphs_preflight_ok: usize,
    pub archive_graphs_preflight_err: usize,
    pub archive_graphs_preflight_panics: usize,
    pub pzfx_conformance: PzfxConformanceSummary,
    pub archive_analysis_diagnostics: BTreeMap<String, AnalysisClassDiagnosticSummary>,
    pub import_ms_dist: SizeDistribution,
}

impl EnginePipelineSummary {
    pub(super) fn to_json(&self) -> Value {
        let diag_map: Map<String, Value> = self.archive_analysis_diagnostics.iter().map(|(k, v)| (k.clone(), v.to_json())).collect();
        let format_import = |ok, err, valid, corrupt, cap, panics| {
            json!({
                "ok": ok, "err": err, "valid_unexpected_err": valid,
                "known_corrupt_err": corrupt, "safety_cap_refused_err": cap, "panics": panics,
            })
        };
        json_obj! {
            "enabled": self.enabled,
            "attempted": self.attempted,
            "import_ok": self.import_ok,
            "import_err": self.import_err,
            "panics": self.panics,
            "pzfx_import": format_import(
                self.pzfx_import_ok, self.pzfx_import_err, self.pzfx_valid_import_err,
                self.pzfx_known_corrupt_err, self.pzfx_safety_cap_err, self.pzfx_panics,
            ),
            "archive_import": format_import(
                self.archive_import_ok, self.archive_import_err, self.archive_valid_import_err,
                self.archive_known_corrupt_err, self.archive_safety_cap_err, self.archive_panics,
            ),
            "parse_failure_classes": self.parse_failure_classes,
            "parse_failure_subclasses": self.parse_failure_subclasses,
            "corrupt_file_classes": self.corrupt_file_classes,
            "safety_cap_refusal_classes": self.safety_cap_refusal_classes,
            "warning_kinds": self.warning_kinds,
            "dropped_sections": self.dropped_sections,
            "archetypes": self.archetypes,
            "subcolumn_modes": self.subcolumn_modes,
            "engine_recalc_ok": self.engine_recalc_ok,
            "engine_recalc_err": self.engine_recalc_err,
            "curvebook_roundtrip_ok": self.curvebook_roundtrip_ok,
            "curvebook_roundtrip_err": self.curvebook_roundtrip_err,
            "curvebook_roundtrip_unexpected_err": self.curvebook_roundtrip_unexpected_err,
            "curvebook_roundtrip_safety_cap_err": self.curvebook_roundtrip_safety_cap_err,
            "curvebook_roundtrip_err_classes": self.curvebook_roundtrip_err_classes,
            "curvebook_roundtrip_diffs": self.curvebook_roundtrip_diffs,
            "pzfx_reexport_fidelity": json_obj! {
                "export_ok": self.pzfx_export_ok,
                "export_err": self.pzfx_export_err,
                "export_panics": self.pzfx_export_panics,
                "export_warning_kinds": self.pzfx_export_warning_kinds,
                "export_dropped_kinds": self.pzfx_export_dropped_kinds,
                "export_insufficient_features": self.pzfx_export_insufficient_features,
                "reimport_ok": self.pzfx_reimport_ok,
                "reimport_err": self.pzfx_reimport_err,
                "reimport_err_classes": self.pzfx_reimport_err_classes,
                "reimport_panics": self.pzfx_reimport_panics,
                "identical_files": self.pzfx_reexport_identical,
                "diff_files": self.pzfx_reexport_diff_files,
                "diffs_total": self.pzfx_reexport_diffs_total,
                "tables_compared": self.pzfx_reexport_tables_compared,
                "cells_compared": self.pzfx_reexport_cells_compared,
                "info_sheets_compared": self.pzfx_reexport_info_sheets_compared,
                "diff_classes": self.pzfx_reexport_diff_classes,
                "diff_subclasses": self.pzfx_reexport_diff_subclasses,
            },
            "archive_data_layer_fidelity": json_obj! {
                "files_checked": self.archive_fidelity_files_checked,
                "tables_checked": self.archive_fidelity_tables_checked,
                "cells_checked": self.archive_fidelity_cells_checked,
                "tables_skipped_with_warning": self.archive_fidelity_tables_skipped_with_warning,
                "diff_files": self.archive_fidelity_diff_files,
                "diffs_total": self.archive_fidelity_diffs_total,
                "diff_classes": self.archive_fidelity_diff_classes,
            },
            "archive_rebuilt_graphs": json_obj! {
                "graphs_rebuilt": self.archive_graphs_rebuilt,
                "files_with_rebuilt_graphs": self.archive_graphs_rebuilt_files,
                "by_kind": self.archive_graphs_rebuilt_by_kind,
                "annotations_imported": self.archive_graph_annotations_imported,
                "preflight_ok": self.archive_graphs_preflight_ok,
                "preflight_err": self.archive_graphs_preflight_err,
                "preflight_panics": self.archive_graphs_preflight_panics,
            },
            "pzfx_conformance": self.pzfx_conformance.to_json(),
            "archive_analysis_diagnostics": Value::Object(diag_map),
            "import_duration_ms": self.import_ms_dist.to_json(),
        }
    }
}

/// Complete aggregate report emitted by `run_with_options` (contains ZERO filenames, titles, cell
/// values, or vendor strings).
#[derive(Debug, Clone, Default)]
pub struct CorpusRunSummary {
    pub observed_at: String,
    pub provenance_present: bool,
    pub provenance_verified: usize,
    pub provenance_missing: usize,
    pub provenance_hash_mismatch: usize,
    pub provenance_size_mismatch: usize,
    pub provenance_missing_on_disk: usize,
    pub skipped_dotfiles: usize,
    pub skipped_manifests_and_logs: usize,
    pub skipped_partial_downloads: usize,
    pub skipped_other_non_format: usize,
    pub read_errors: usize,
    pub counts_by_source: BTreeMap<String, usize>,
    pub counts_by_licence: BTreeMap<String, usize>,
    pub counts_by_format: BTreeMap<String, usize>,
    pub pcff_binary_total: usize,
    pub pcff_with_pzfx_ext: usize,
    pub pcff_with_archive_ext: usize,
    pub pzf_ext_total: usize,
    pub pzfx_xml_total: usize,
    pub archive_total: usize,
    pub pzfx_size_dist: SizeDistribution,
    pub pcff_size_dist: SizeDistribution,
    pub archive_size_dist: SizeDistribution,
    pub archive_entry_count_dist: SizeDistribution,
    pub pzfx_encodings: BTreeMap<String, usize>,
    pub pzfx_xml_versions: BTreeMap<String, usize>,
    pub pzfx_root_shapes: BTreeMap<String, usize>,
    pub pzfx_parse_errors: BTreeMap<String, usize>,
    pub pzfx_with_doctype: usize,
    pub pzfx_with_trailing_non_ws: usize,
    pub pzfx_trailing_classes: BTreeMap<String, usize>,
    pub pzfx_trailing_bytes_dist: SizeDistribution,
    pub pzfx_with_template: usize,
    pub pzfx_template_elements_total: usize,
    pub pzfx_template_body_classes: BTreeMap<String, usize>,
    pub pzfx_template_bytes_dist: SizeDistribution,
    pub pzfx_tables_total: usize,
    pub pzfx_huge_tables_total: usize,
    pub pzfx_files_with_huge_table: usize,
    pub pzfx_huge_table_min_ycols: Option<usize>,
    pub pzfx_huge_table_max_ycols: usize,
    pub pzfx_huge_table_min_subcols: Option<usize>,
    pub pzfx_huge_table_max_subcols: usize,
    pub pzfx_huge_table_types: BTreeMap<String, usize>,
    pub pzfx_max_regular_ycols: usize,
    pub pzfx_max_regular_subcols: usize,
    pub pzfx_table_types: BTreeMap<String, usize>,
    pub pzfx_y_formats: BTreeMap<String, usize>,
    pub pzfx_y_format_subcols: BTreeMap<String, usize>,
    pub pzfx_x_formats: BTreeMap<String, usize>,
    pub pzfx_x_ev_formats: BTreeMap<String, usize>,
    pub pzfx_x_ev_subcols: BTreeMap<String, usize>,
    pub pzfx_table_seq_refs: usize,
    pub pzfx_table_seq_direct_tables: usize,
    pub pzfx_table_seq_selected: BTreeMap<String, usize>,
    pub pzfx_info_seq_refs: usize,
    pub pzfx_info_seq_direct_infos: usize,
    pub pzfx_info_seq_selected: BTreeMap<String, usize>,
    pub pzfx_color_attrs: BTreeMap<String, usize>,
    pub pzfx_x_prog_attrs: BTreeMap<String, usize>,
    pub pzfx_excluded_values: BTreeMap<String, usize>,
    pub pzfx_rich_text_tags: BTreeMap<String, usize>,
    pub pzfx_files_with_symbol_font: usize,
    pub pzfx_files_with_subcol_titles: usize,
    pub pzfx_files_with_decimals: usize,
    pub pzfx_info_constant_shapes: BTreeMap<String, usize>,
    pub pzfx_cv_diagnostics: CvDiagnosticStats,
    pub archive_parse_errors: BTreeMap<String, usize>,
    pub archive_zip64_count: usize,
    pub archive_backslash_count: usize,
    pub archive_non_utf8_count: usize,
    pub archive_compression_methods: BTreeMap<u16, usize>,
    pub archive_csv_entries_total: usize,
    pub archive_json_entries_total: usize,
    pub archive_image_entries_total: usize,
    pub archive_xml_entries_total: usize,
    pub archive_opaque_entries_total: usize,
    pub archive_files_with_opaque: usize,
    pub archive_opaque_extensions: BTreeMap<String, usize>,
    pub archive_path_templates: BTreeMap<String, usize>,
    pub archive_dialects: BTreeMap<String, usize>,
    pub archive_app_versions: BTreeMap<String, usize>,
    pub archive_major_versions: BTreeMap<u32, usize>,
    pub archive_version_keys: BTreeMap<String, BTreeMap<String, usize>>,
    pub archive_document_json_keys: BTreeMap<String, usize>,
    pub archive_sheets_subkeys: BTreeMap<String, usize>,
    pub archive_sheet_attrs_map_keys: BTreeMap<String, usize>,
    pub archive_role_json_keys: BTreeMap<String, BTreeMap<String, usize>>,
    pub archive_data_formats: BTreeMap<String, usize>,
    pub archive_table_types: BTreeMap<String, usize>,
    pub archive_analysis_classes: BTreeMap<String, usize>,
    pub archive_csv_header_probe: BTreeMap<String, usize>,
    pub archive_x_vs_row_titles_probe: BTreeMap<String, usize>,
    pub archive_analysis_result_shapes: BTreeMap<String, usize>,
    pub archive_files_with_analysis_params: usize,
    pub archive_files_with_graph_previews: usize,
    pub archive_files_with_exclusions: usize,
    pub archive_files_with_info_sheets: usize,
    pub archive_high_low_probe: HighLowOffsetProbe,
    pub archive_cv_probe: CvDiagnosticStats,
    pub archive_gate_met: bool,
    pub structural_only: bool,
    pub pipeline: EnginePipelineSummary,
}

impl CorpusRunSummary {
    pub(super) fn to_json(&self) -> Value {
        json!({
            "observed_at": self.observed_at,
            "provenance": {
                "present": self.provenance_present,
                "verified": self.provenance_verified,
                "missing": self.provenance_missing,
                "hash_mismatch": self.provenance_hash_mismatch,
                "size_mismatch": self.provenance_size_mismatch,
                "missing_on_disk": self.provenance_missing_on_disk,
            },
            "skipped": {
                "dotfiles": self.skipped_dotfiles,
                "manifests_and_logs": self.skipped_manifests_and_logs,
                "partial_downloads": self.skipped_partial_downloads,
                "other_non_format": self.skipped_other_non_format,
                "read_errors": self.read_errors,
            },
            "counts": {
                "by_source": self.counts_by_source,
                "by_licence": self.counts_by_licence,
                "by_format": self.counts_by_format,
                "pzfx_xml": self.pzfx_xml_total,
                "pcff_binary_unsupported_by_design": self.pcff_binary_total,
                "pcff_with_pzfx_ext": self.pcff_with_pzfx_ext,
                "pcff_with_archive_ext": self.pcff_with_archive_ext,
                "pzf_ext_total": self.pzf_ext_total,
                "archive_containers": self.archive_total,
            },
            "distributions": {
                "pzfx_bytes": self.pzfx_size_dist.to_json(),
                "pcff_bytes": self.pcff_size_dist.to_json(),
                "archive_bytes": self.archive_size_dist.to_json(),
                "archive_entry_counts": self.archive_entry_count_dist.to_json(),
            },
            "pzfx_observations": self.pzfx_observations_json(),
            "archive_observations": self.archive_observations_json(),
            "curvebook_pipeline": self.pipeline.to_json(),
        })
    }

    fn pzfx_observations_json(&self) -> Value {
        json_obj! {
            "encodings": self.pzfx_encodings,
            "xml_schema_versions": self.pzfx_xml_versions,
            "root_shapes": self.pzfx_root_shapes,
            "parse_errors": self.pzfx_parse_errors,
            "with_doctype": self.pzfx_with_doctype,
            "with_trailing_non_ws": self.pzfx_with_trailing_non_ws,
            "trailing_classes": self.pzfx_trailing_classes,
            "trailing_non_ws_bytes": self.pzfx_trailing_bytes_dist.to_json(),
            "with_template": self.pzfx_with_template,
            "template_elements_total": self.pzfx_template_elements_total,
            "template_body_classes": self.pzfx_template_body_classes,
            "template_bytes": self.pzfx_template_bytes_dist.to_json(),
            "tables_total": self.pzfx_tables_total,
            "huge_tables_total": self.pzfx_huge_tables_total,
            "files_with_huge_table": self.pzfx_files_with_huge_table,
            "huge_table_ycols_range": json!([self.pzfx_huge_table_min_ycols, self.pzfx_huge_table_max_ycols]),
            "huge_table_subcols_range": json!([self.pzfx_huge_table_min_subcols, self.pzfx_huge_table_max_subcols]),
            "huge_table_types": self.pzfx_huge_table_types,
            "regular_table_max_ycols": self.pzfx_max_regular_ycols,
            "regular_table_max_subcols": self.pzfx_max_regular_subcols,
            "table_types": self.pzfx_table_types,
            "y_formats": self.pzfx_y_formats,
            "y_format_subcols": self.pzfx_y_format_subcols,
            "x_formats": self.pzfx_x_formats,
            "x_ev_formats": self.pzfx_x_ev_formats,
            "x_ev_subcols": self.pzfx_x_ev_subcols,
            "table_seq_refs": self.pzfx_table_seq_refs,
            "table_seq_direct_tables": self.pzfx_table_seq_direct_tables,
            "table_seq_selected": self.pzfx_table_seq_selected,
            "info_seq_refs": self.pzfx_info_seq_refs,
            "info_seq_direct_infos": self.pzfx_info_seq_direct_infos,
            "info_seq_selected": self.pzfx_info_seq_selected,
            "color_attrs": self.pzfx_color_attrs,
            "x_progression_attrs": self.pzfx_x_prog_attrs,
            "excluded_attr_values": self.pzfx_excluded_values,
            "rich_text_tags": self.pzfx_rich_text_tags,
            "files_with_symbol_font": self.pzfx_files_with_symbol_font,
            "files_with_subcolumn_titles": self.pzfx_files_with_subcol_titles,
            "files_with_decimals_attr": self.pzfx_files_with_decimals,
            "info_constant_shapes": self.pzfx_info_constant_shapes,
            "cv_2subcol_diagnostics": self.pzfx_cv_diagnostics.to_json(),
        }
    }

    fn archive_observations_json(&self) -> Value {
        json_obj! {
            "gate_1_3_met": self.archive_gate_met,
            "gate_min_files": MIN_ARCHIVE_GATE_FILES,
            "gate_min_major_versions": MIN_ARCHIVE_GATE_MAJOR_VERSIONS,
            "parse_errors": self.archive_parse_errors,
            "zip64_files": self.archive_zip64_count,
            "backslash_path_files": self.archive_backslash_count,
            "non_utf8_name_files": self.archive_non_utf8_count,
            "compression_methods": self.archive_compression_methods,
            "csv_entries_total": self.archive_csv_entries_total,
            "json_entries_total": self.archive_json_entries_total,
            "image_entries_total": self.archive_image_entries_total,
            "xml_entries_total": self.archive_xml_entries_total,
            "opaque_entries_total": self.archive_opaque_entries_total,
            "files_with_opaque_entries": self.archive_files_with_opaque,
            "opaque_extensions": self.archive_opaque_extensions,
            "path_templates": self.archive_path_templates,
            "dialects": self.archive_dialects,
            "app_versions": self.archive_app_versions,
            "major_versions": self.archive_major_versions,
            "version_keys": self.archive_version_keys,
            "document_json_keys": self.archive_document_json_keys,
            "sheets_subkeys": self.archive_sheets_subkeys,
            "sheet_attrs_map_keys": self.archive_sheet_attrs_map_keys,
            "role_json_keys": self.archive_role_json_keys,
            "data_formats": self.archive_data_formats,
            "table_types": self.archive_table_types,
            "analysis_classes": self.archive_analysis_classes,
            "csv_header_probe": self.archive_csv_header_probe,
            "x_vs_row_titles_probe": self.archive_x_vs_row_titles_probe,
            "analysis_result_shapes": self.archive_analysis_result_shapes,
            "files_with_analysis_params_json": self.archive_files_with_analysis_params,
            "files_with_graph_previews": self.archive_files_with_graph_previews,
            "files_with_exclusions_key": self.archive_files_with_exclusions,
            "files_with_info_sheets": self.archive_files_with_info_sheets,
            "high_low_probe": self.archive_high_low_probe.to_json(),
            "cv_probe": self.archive_cv_probe.to_json(),
        }
    }
}

/// Execute the corpus verification, structural observation, and optional CurveBook pipeline.
fn write_pretty_json(path: &Path, val: &Value, label: &str) -> Result<(), String> {
    let mut txt = serde_json::to_string_pretty(val).map_err(|e| format!("serialize {label}: {e}"))?;
    txt.push('\n');
    write_atomic(path, txt.as_bytes()).map_err(|e| format!("write {label}: {e}"))
}

pub(super) fn write_observation_ledger(
    dir: &Path,
    summary: &CorpusRunSummary,
    pzfx_records: &[Value],
    archive_records: &[Value],
    pzfx_profile: &DialectProfile,
    archive_profile: &DialectProfile,
) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("create ledger dir: {e}"))?;
    write_pretty_json(&dir.join("summary.json"), &summary.to_json(), "summary.json")?;
    write_jsonl(&dir.join("pzfx-observations.jsonl"), pzfx_records)?;
    write_jsonl(&dir.join("archive-observations.jsonl"), archive_records)?;
    write_pretty_json(&dir.join("pzfx-dialect-profile.json"), &pzfx_profile.to_json(), "pzfx-dialect-profile.json")?;
    write_pretty_json(&dir.join("archive-dialect-profile.json"), &archive_profile.to_json(), "archive-dialect-profile.json")
}

fn write_jsonl(path: &Path, records: &[Value]) -> Result<(), String> {
    let mut out = String::new();
    for rec in records {
        let line = serde_json::to_string(rec).map_err(|e| format!("serialize jsonl record: {e}"))?;
        out.push_str(&line);
        out.push('\n');
    }
    write_atomic(path, out.as_bytes()).map_err(|e| format!("write ledger jsonl: {e}"))
}

fn size_quad(d: &SizeDistribution) -> (u64, u64, u64, u64) {
    (d.min, d.p50, d.p95, d.max)
}

fn print_opt_map<K: std::fmt::Display, V: std::fmt::Display>(label: &str, map: &BTreeMap<K, V>) {
    if !map.is_empty() {
        println!("  {label}: {}", format_map(map));
    }
}

pub(super) fn print_aggregate_summary(s: &CorpusRunSummary) {
    println!("interop-corpus aggregate summary ({}):", s.observed_at);
    println!(
        "  provenance: present={}, verified={}, missing={}, hash_mismatch={}, size_mismatch={}, missing_on_disk={}",
        s.provenance_present,
        s.provenance_verified,
        s.provenance_missing,
        s.provenance_hash_mismatch,
        s.provenance_size_mismatch,
        s.provenance_missing_on_disk
    );
    println!(
        "  skipped: dotfiles={}, manifests_and_logs={}, partial_downloads={}, other_non_format={}, read_errors={}",
        s.skipped_dotfiles, s.skipped_manifests_and_logs, s.skipped_partial_downloads, s.skipped_other_non_format, s.read_errors
    );
    println!("  by_source: {}", format_map(&s.counts_by_source));
    println!("  by_licence: {}", format_map(&s.counts_by_licence));
    println!("  by_format: {}", format_map(&s.counts_by_format));
    println!(
        "  pcff_binary (unsupported by design): total={} (with .pzfx ext={}, with .prism ext={}, with .pzf ext={})",
        s.pcff_binary_total, s.pcff_with_pzfx_ext, s.pcff_with_archive_ext, s.pzf_ext_total
    );
    println!(
        "  size_bytes: .pzfx={:?}, pcff={:?}, .prism={:?}",
        size_quad(&s.pzfx_size_dist),
        size_quad(&s.pcff_size_dist),
        size_quad(&s.archive_size_dist)
    );
    println!(
        "  .pzfx structure: xml_files={}, encodings={}, xml_versions={}, trailing_non_ws={}, template_files={} (elems={}), tables={}, huge_tables={} (files={})",
        s.pzfx_xml_total,
        format_map(&s.pzfx_encodings),
        format_map(&s.pzfx_xml_versions),
        s.pzfx_with_trailing_non_ws,
        s.pzfx_with_template,
        s.pzfx_template_elements_total,
        s.pzfx_tables_total,
        s.pzfx_huge_tables_total,
        s.pzfx_files_with_huge_table
    );
    println!(
        "  .pzfx tables: types={}, y_formats={}, x_formats={}, x_ev_formats={}",
        format_map(&s.pzfx_table_types),
        format_map(&s.pzfx_y_formats),
        format_map(&s.pzfx_x_formats),
        format_map(&s.pzfx_x_ev_formats)
    );
    println!(
        "  .pzfx sequences: TableSequence(refs={}, direct_tables={}, selected={}), InfoSequence(refs={}, direct_infos={}, selected={})",
        s.pzfx_table_seq_refs,
        s.pzfx_table_seq_direct_tables,
        format_map(&s.pzfx_table_seq_selected),
        s.pzfx_info_seq_refs,
        s.pzfx_info_seq_direct_infos,
        format_map(&s.pzfx_info_seq_selected)
    );
    println!(
        "  .pzfx cv_diagnostics: tables={}, y_cols={}, pairs={}, s1>abs(s0)={}, s1_in_0..100={}, log10_slope_r={:?}",
        s.pzfx_cv_diagnostics.cv_tables,
        s.pzfx_cv_diagnostics.cv_y_columns,
        s.pzfx_cv_diagnostics.numeric_pairs,
        s.pzfx_cv_diagnostics.s1_gt_abs_s0_count,
        s.pzfx_cv_diagnostics.s1_values_in_0_to_100,
        s.pzfx_cv_diagnostics.log_log_slope_and_r()
    );
    println!(
        "  .prism structure: files={}, gate_1_3_met={}, major_versions={}, app_versions={}, dialects={}, entry_count(min/p50/p95/max)={:?}, opaque_entries={} (files={}, exts={})",
        s.archive_total,
        s.archive_gate_met,
        format_map(&s.archive_major_versions),
        format_map(&s.archive_app_versions),
        format_map(&s.archive_dialects),
        size_quad(&s.archive_entry_count_dist),
        s.archive_opaque_entries_total,
        s.archive_files_with_opaque,
        format_map(&s.archive_opaque_extensions)
    );
    println!(
        "  .prism data: data_formats={}, table_types={}, analysis_classes={}, csv_header_probe={}, x_vs_row_titles={}",
        format_map(&s.archive_data_formats),
        format_map(&s.archive_table_types),
        format_map(&s.archive_analysis_classes),
        format_map(&s.archive_csv_header_probe),
        format_map(&s.archive_x_vs_row_titles_probe)
    );
    if s.pipeline.enabled {
        print_pipeline_summary(&s.pipeline);
    } else {
        println!("  curvebook pipeline: skipped (--structural-only)");
    }
}

fn print_pipeline_summary(p: &EnginePipelineSummary) {
    println!(
        "  curvebook pipeline: attempted={}, import_ok={}, import_err={}, panics={}, recalc_ok={}, recalc_err={}, roundtrip_ok={}, roundtrip_unexpected_err={}, roundtrip_safety_cap_err={}, roundtrip_diffs={}",
        p.attempted,
        p.import_ok,
        p.import_err,
        p.panics,
        p.engine_recalc_ok,
        p.engine_recalc_err,
        p.curvebook_roundtrip_ok,
        p.curvebook_roundtrip_unexpected_err,
        p.curvebook_roundtrip_safety_cap_err,
        p.curvebook_roundtrip_diffs
    );
    println!(
        "  pipeline per-format import: .pzfx(ok={}, err={}, valid_err={}, corrupt_err={}, safety_cap_err={}, panics={}), .prism(ok={}, err={}, valid_err={}, corrupt_err={}, safety_cap_err={}, panics={})",
        p.pzfx_import_ok,
        p.pzfx_import_err,
        p.pzfx_valid_import_err,
        p.pzfx_known_corrupt_err,
        p.pzfx_safety_cap_err,
        p.pzfx_panics,
        p.archive_import_ok,
        p.archive_import_err,
        p.archive_valid_import_err,
        p.archive_known_corrupt_err,
        p.archive_safety_cap_err,
        p.archive_panics
    );
    print_opt_map("pipeline corrupt_third_party_files", &p.corrupt_file_classes);
    print_opt_map("pipeline safety_cap_refusals", &p.safety_cap_refusal_classes);
    println!("  pipeline parse_failure_classes: {}", format_map(&p.parse_failure_classes));
    print_opt_map("pipeline parse_failure_subclasses", &p.parse_failure_subclasses);
    print_opt_map("pipeline curvebook_roundtrip_err_classes", &p.curvebook_roundtrip_err_classes);
    println!("  pipeline warning_kinds: {}", format_map(&p.warning_kinds));
    println!("  pipeline dropped_sections: {}", format_map(&p.dropped_sections));
    println!("  pipeline archetypes: {}", format_map(&p.archetypes));
    println!("  pipeline subcolumn_modes: {}", format_map(&p.subcolumn_modes));
    println!(
        "  .prism rebuilt graphs: graphs={}, files={}, annotations={}, preflight_ok={}, preflight_err={}, preflight_panics={}, by_kind={}",
        p.archive_graphs_rebuilt,
        p.archive_graphs_rebuilt_files,
        p.archive_graph_annotations_imported,
        p.archive_graphs_preflight_ok,
        p.archive_graphs_preflight_err,
        p.archive_graphs_preflight_panics,
        format_map(&p.archive_graphs_rebuilt_by_kind)
    );
    println!(
        "  .pzfx re-export fidelity (§6.2): export_ok={}, export_err={}, export_panics={}, reimport_ok={}, reimport_err={}, reimport_panics={}, identical={}, diff_files={}, diffs_total={}, tables={}, cells={}, info_sheets={}, diff_classes={}",
        p.pzfx_export_ok,
        p.pzfx_export_err,
        p.pzfx_export_panics,
        p.pzfx_reimport_ok,
        p.pzfx_reimport_err,
        p.pzfx_reimport_panics,
        p.pzfx_reexport_identical,
        p.pzfx_reexport_diff_files,
        p.pzfx_reexport_diffs_total,
        p.pzfx_reexport_tables_compared,
        p.pzfx_reexport_cells_compared,
        p.pzfx_reexport_info_sheets_compared,
        format_map(&p.pzfx_reexport_diff_classes)
    );
    print_opt_map(".pzfx reimport_err_classes", &p.pzfx_reimport_err_classes);
    print_opt_map(".pzfx reexport_diff_subclasses", &p.pzfx_reexport_diff_subclasses);
    println!(
        "  .pzfx export warnings: kinds={}, dropped={}, insufficient_features={}",
        format_map(&p.pzfx_export_warning_kinds),
        format_map(&p.pzfx_export_dropped_kinds),
        format_map(&p.pzfx_export_insufficient_features)
    );
    println!(
        "  .prism data-layer fidelity (§6.2): files_checked={}, tables_checked={}, cells_checked={}, skipped_with_warning={}, diff_files={}, diffs_total={}, diff_classes={}",
        p.archive_fidelity_files_checked,
        p.archive_fidelity_tables_checked,
        p.archive_fidelity_cells_checked,
        p.archive_fidelity_tables_skipped_with_warning,
        p.archive_fidelity_diff_files,
        p.archive_fidelity_diffs_total,
        format_map(&p.archive_fidelity_diff_classes)
    );
    let c = &p.pzfx_conformance;
    println!(
        "  .pzfx conformance (§6.3): evaluated={}, static_table(rows={}, conformant={}, insufficient={}, sync_errors={}), synthetic(cases={}, det={}, rt_ok={}, rt_diffs={}, conformant={}, non_conformant={}), reexported(checked={}, conformant={}, non_conformant={})",
        c.evaluated,
        c.static_table_rows_total,
        c.static_table_conformant_rows,
        c.static_table_insufficient_rows,
        c.static_table_sync_errors.len(),
        c.synthetic_cases_total,
        c.synthetic_determinism_ok,
        c.synthetic_roundtrip_ok,
        c.synthetic_roundtrip_diffs,
        c.synthetic_conformant_cases,
        c.synthetic_non_conformant_cases,
        c.reexported_files_checked,
        c.reexported_conformant_files,
        c.reexported_non_conformant_files
    );
    if !c.static_table_sync_errors.is_empty() {
        println!("  .pzfx static_table_sync_errors: {:?}", c.static_table_sync_errors);
    }
    print_opt_map(".pzfx synthetic_violations", &c.synthetic_violations);
    print_opt_map(".pzfx reexported_violations", &c.reexported_violations);
    if !c.synthetic_insufficient_features.is_empty() || !c.reexported_insufficient_features.is_empty() {
        println!(
            "  .pzfx insufficient_corpus_coverage: synthetic={}, reexported={}",
            format_map(&c.synthetic_insufficient_features),
            format_map(&c.reexported_insufficient_features)
        );
    }
    println!("  .prism analysis diagnostics (Step 7, {} classes):", p.archive_analysis_diagnostics.len());
    for (cls, d) in &p.archive_analysis_diagnostics {
        println!(
            "    {cls}: status={}, kind={}, observed={}, clean={}, blocked={}, unresolv={}, recomp_ok={}, recomp_fail={}, panics={}, scalars(cached={}, recomp={}, compared={}, agreed={}, disagreed={}), pairwise(compared={}, agreed={})",
            d.mapping_status,
            d.curvebook_kind,
            d.analyses_observed,
            d.translated_clean,
            d.translated_blocked,
            d.incompatible_or_unresolved_source,
            d.recomputed_ok,
            d.recomputed_failed,
            d.recompute_panics,
            d.cached_scalars_total,
            d.recomputed_scalars_total,
            d.scalars_compared,
            d.scalars_agreed,
            d.scalars_disagreed,
            d.pairwise_compared,
            d.pairwise_agreed,
        );
        for (variant_label, v) in &d.variants {
            println!(
                "      design `{variant_label}`: recomp_ok={}, compared={}, agreed={}, sources={}, pairwise={}/{}",
                v.recomputed_ok,
                v.analyses_compared,
                v.analyses_fully_agreed,
                v.source_records_compared.len(),
                v.pairwise_agreed,
                v.pairwise_compared,
            );
        }
    }
}

pub(super) fn format_map<K: std::fmt::Display, V: std::fmt::Display>(map: &BTreeMap<K, V>) -> String {
    if map.is_empty() {
        return String::from("{}");
    }
    let parts: Vec<String> = map.iter().map(|(k, v)| format!("{k}={v}")).collect();
    format!("{{{}}}", parts.join(", "))
}
