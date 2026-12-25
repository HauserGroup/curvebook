//! Corpus observation folding, 7-step engine pipeline execution, and error classification.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

use super::fidelity::verify_archive_data_layer_and_analyses;
use super::profile::{CandidateStructure, DialectProfileBuilder};
use super::synthetic::format_error_class;
use crate::observe::{ArchiveObservation, ObservedArchiveCache, PzfxObservation, observe_pzfx_bytes};
use crate::report::{AnalysisClassDiagnosticSummary, CorpusRunSummary, EnginePipelineSummary};
use crate::{InteropFormat, bump_count, bump_key, merge_counts};

/// Aggregate §6.3 `.pzfx` corpus conformance and static coverage-table verification results.
#[derive(Debug, Clone, Default)]
pub struct PzfxConformanceSummary {
    pub evaluated: bool,
    pub static_table_rows_total: usize,
    pub static_table_conformant_rows: usize,
    pub static_table_insufficient_rows: usize,
    pub static_table_sync_errors: Vec<String>,
    pub synthetic_cases_total: usize,
    pub synthetic_determinism_ok: usize,
    pub synthetic_roundtrip_ok: usize,
    pub synthetic_roundtrip_diffs: usize,
    pub synthetic_conformant_cases: usize,
    pub synthetic_non_conformant_cases: usize,
    pub synthetic_violations: BTreeMap<String, usize>,
    pub synthetic_insufficient_features: BTreeMap<String, usize>,
    pub reexported_files_checked: usize,
    pub reexported_conformant_files: usize,
    pub reexported_non_conformant_files: usize,
    pub reexported_violations: BTreeMap<String, usize>,
    pub reexported_insufficient_features: BTreeMap<String, usize>,
}

impl PzfxConformanceSummary {
    pub(crate) fn to_json(&self) -> Value {
        json!({
            "evaluated": self.evaluated,
            "static_table_rows_total": self.static_table_rows_total,
            "static_table_conformant_rows": self.static_table_conformant_rows,
            "static_table_insufficient_rows": self.static_table_insufficient_rows,
            "static_table_sync_errors": self.static_table_sync_errors,
            "synthetic_cases_total": self.synthetic_cases_total,
            "synthetic_determinism_ok": self.synthetic_determinism_ok,
            "synthetic_roundtrip_ok": self.synthetic_roundtrip_ok,
            "synthetic_roundtrip_diffs": self.synthetic_roundtrip_diffs,
            "synthetic_conformant_cases": self.synthetic_conformant_cases,
            "synthetic_non_conformant_cases": self.synthetic_non_conformant_cases,
            "synthetic_violations": self.synthetic_violations,
            "synthetic_insufficient_features": self.synthetic_insufficient_features,
            "reexported_files_checked": self.reexported_files_checked,
            "reexported_conformant_files": self.reexported_conformant_files,
            "reexported_non_conformant_files": self.reexported_non_conformant_files,
            "reexported_violations": self.reexported_violations,
            "reexported_insufficient_features": self.reexported_insufficient_features,
        })
    }
}

/// Per-design Step 7 cached-vs-recomputed agreement and source-diversity counters.
pub(crate) fn fold_pzfx_observation(
    obs: &PzfxObservation,
    summary: &mut CorpusRunSummary,
    trailing_sizes: &mut Vec<u64>,
    template_sizes: &mut Vec<u64>,
    profile_builder: &mut DialectProfileBuilder,
) {
    bump_key(&mut summary.pzfx_encodings, &obs.encoding);
    bump_key(&mut summary.pzfx_xml_versions, obs.xml_schema_version.as_deref().unwrap_or("<missing>"));
    bump_key(&mut summary.pzfx_root_shapes, &obs.root_shape);
    if let Some(err) = &obs.parse_error_class {
        bump_key(&mut summary.pzfx_parse_errors, err);
    }
    summary.pzfx_with_doctype += usize::from(obs.has_doctype);
    if obs.trailing_non_ws_bytes > 0 {
        summary.pzfx_with_trailing_non_ws += 1;
        trailing_sizes.push(obs.trailing_non_ws_bytes as u64);
    }
    bump_key(&mut summary.pzfx_trailing_classes, &obs.trailing_class);
    if obs.template_elements > 0 {
        summary.pzfx_with_template += 1;
        summary.pzfx_template_elements_total += obs.template_elements;
        template_sizes.push(obs.template_total_bytes as u64);
    }
    merge_counts(&mut summary.pzfx_template_body_classes, &obs.template_body_classes);
    summary.pzfx_tables_total += obs.table_count;
    summary.pzfx_huge_tables_total += obs.huge_table_count;
    summary.pzfx_files_with_huge_table += usize::from(obs.huge_table_count > 0);
    for (ycols, subcols, _rows, tt) in &obs.huge_table_dims {
        summary.pzfx_huge_table_min_ycols = Some(summary.pzfx_huge_table_min_ycols.map_or(*ycols, |m| m.min(*ycols)));
        summary.pzfx_huge_table_max_ycols = summary.pzfx_huge_table_max_ycols.max(*ycols);
        summary.pzfx_huge_table_min_subcols = Some(summary.pzfx_huge_table_min_subcols.map_or(*subcols, |m| m.min(*subcols)));
        summary.pzfx_huge_table_max_subcols = summary.pzfx_huge_table_max_subcols.max(*subcols);
        bump_key(&mut summary.pzfx_huge_table_types, tt);
    }
    summary.pzfx_max_regular_ycols = summary.pzfx_max_regular_ycols.max(obs.max_regular_table_ycols);
    summary.pzfx_max_regular_subcols = summary.pzfx_max_regular_subcols.max(obs.max_regular_table_subcols);
    merge_counts(&mut summary.pzfx_table_types, &obs.table_type_hist);
    merge_counts(&mut summary.pzfx_y_formats, &obs.y_format_hist);
    merge_counts(&mut summary.pzfx_y_format_subcols, &obs.y_format_subcols_hist);
    merge_counts(&mut summary.pzfx_x_formats, &obs.x_format_hist);
    merge_counts(&mut summary.pzfx_x_ev_formats, &obs.x_ev_format_hist);
    merge_counts(&mut summary.pzfx_x_ev_subcols, &obs.x_ev_subcols_hist);
    summary.pzfx_table_seq_refs += obs.table_seq_ref_count;
    summary.pzfx_table_seq_direct_tables += obs.table_seq_direct_table_count;
    merge_counts(&mut summary.pzfx_table_seq_selected, &obs.table_seq_selected_values);
    summary.pzfx_info_seq_refs += obs.info_seq_ref_count;
    summary.pzfx_info_seq_direct_infos += obs.info_seq_direct_info_count;
    merge_counts(&mut summary.pzfx_info_seq_selected, &obs.info_seq_selected_values);
    merge_counts(&mut summary.pzfx_color_attrs, &obs.color_attr_names);
    merge_counts(&mut summary.pzfx_x_prog_attrs, &obs.x_progression_attr_names);
    merge_counts(&mut summary.pzfx_excluded_values, &obs.excluded_attr_values);
    merge_counts(&mut summary.pzfx_rich_text_tags, &obs.rich_text_tags);
    summary.pzfx_files_with_symbol_font += usize::from(obs.has_symbol_font);
    summary.pzfx_files_with_subcol_titles += usize::from(obs.has_subcolumn_titles);
    summary.pzfx_files_with_decimals += usize::from(obs.has_decimals_attr);
    merge_counts(&mut summary.pzfx_info_constant_shapes, &obs.info_constant_shapes);
    summary.pzfx_cv_diagnostics.merge(&obs.cv_diagnostics);

    if obs.parse_error_class.is_none() && obs.root_shape != "xslt_wrapped_root" {
        let features = pzfx_observation_feature_set(obs);
        profile_builder.record_file(&obs.file_id, &obs.record_id, &features, &obs.parent_child_orders);
    }
}

fn pzfx_observation_feature_set(obs: &PzfxObservation) -> BTreeSet<String> {
    let mut features = BTreeSet::new();
    for (parent, child) in &obs.parent_child_pairs {
        features.insert(format!("elem:{parent}/{child}"));
    }
    for (elem, attrs) in &obs.element_attrs {
        for attr in attrs {
            features.insert(format!("attr:{elem}@{attr}"));
        }
    }
    for tt in obs.table_type_hist.keys() {
        features.insert(format!("table_type:{tt}"));
    }
    for yf in obs.y_format_subcols_hist.keys() {
        features.insert(format!("y_format:{yf}"));
    }
    features
}

/// Convert a parsed [`PzfxObservation`] into a [`CandidateStructure`] for §6.3 conformance checks.
#[must_use]
pub fn candidate_from_pzfx_observation(obs: &PzfxObservation) -> CandidateStructure {
    CandidateStructure {
        emitted_features: pzfx_observation_feature_set(obs),
        parent_child_orders: obs.parent_child_orders.clone(),
        coverage_features: BTreeSet::new(),
    }
}

/// Normalize a `PzfxDataLayerDifference::location` into a structural-only class with all sheet IDs
/// and numeric indices stripped so zero user identifiers leak into summaries or ledgers.
#[must_use]
pub fn classify_pzfx_diff_location(location: &str) -> String {
    let mut out = String::with_capacity(location.len());
    let mut depth = 0usize;
    for ch in location.chars() {
        match ch {
            '[' => depth += 1,
            ']' => depth = depth.saturating_sub(1),
            _ if depth == 0 => out.push(ch),
            _ => {}
        }
    }
    if out.is_empty() { String::from("unknown") } else { out }
}

pub(super) fn extract_backtick_feature(detail: &str) -> Option<String> {
    let rest = detail.strip_prefix("feature `")?;
    let end = rest.find('`')?;
    rest.get(..end).filter(|s| !s.is_empty()).map(str::to_owned)
}

pub(super) fn classify_blocking_option(raw: &str) -> String {
    if raw.starts_with("unmapped nonlinear equation ") {
        return String::from("unmapped_nonlinear_equation");
    }
    if let Some((prefix, rest)) = raw.split_once('`')
        && let Some((tok, _)) = rest.split_once('`')
    {
        let clean_prefix = prefix.trim().replace(' ', "_");
        let is_enum = !tok.is_empty() && tok.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_');
        return if is_enum { format!("{clean_prefix}:{tok}") } else { format!("{clean_prefix}:<other>") };
    }
    raw.trim().replace(' ', "_")
}

pub(crate) fn fold_archive_observation(obs: &ArchiveObservation, summary: &mut CorpusRunSummary, profile_builder: &mut DialectProfileBuilder) {
    if let Some(err) = &obs.parse_error_class {
        bump_key(&mut summary.archive_parse_errors, err);
        return;
    }
    summary.archive_zip64_count += usize::from(obs.uses_zip64);
    summary.archive_backslash_count += usize::from(obs.has_backslash_paths);
    summary.archive_non_utf8_count += usize::from(obs.has_non_utf8_names);
    for &m in &obs.compression_methods {
        bump_count(&mut summary.archive_compression_methods, m);
    }
    summary.archive_csv_entries_total += obs.csv_entries;
    summary.archive_json_entries_total += obs.json_entries;
    summary.archive_image_entries_total += obs.image_entries;
    summary.archive_xml_entries_total += obs.xml_entries;
    summary.archive_opaque_entries_total += obs.opaque_entries;
    summary.archive_files_with_opaque += usize::from(obs.opaque_entries > 0);
    merge_counts(&mut summary.archive_opaque_extensions, &obs.opaque_extensions);
    merge_counts(&mut summary.archive_path_templates, &obs.path_templates);
    bump_key(&mut summary.archive_dialects, &obs.dialect);
    if let Some(av) = &obs.app_version {
        bump_key(&mut summary.archive_app_versions, av);
    }
    if let Some(maj) = obs.major_version {
        bump_count(&mut summary.archive_major_versions, maj);
    }
    for (k, v) in &obs.version_keys {
        bump_key(summary.archive_version_keys.entry(k.clone()).or_default(), v);
    }
    for (k, ty) in &obs.document_json_keys {
        bump_count(&mut summary.archive_document_json_keys, format!("{k}:{ty}"));
    }
    merge_counts(&mut summary.archive_sheets_subkeys, &obs.sheets_subkeys);
    for k in &obs.sheet_attrs_map_keys {
        bump_key(&mut summary.archive_sheet_attrs_map_keys, k);
    }
    for (role, keys) in &obs.role_json_keys {
        let entry = summary.archive_role_json_keys.entry(role.clone()).or_default();
        for k in keys {
            bump_key(entry, k);
        }
    }
    merge_counts(&mut summary.archive_data_formats, &obs.data_formats);
    merge_counts(&mut summary.archive_table_types, &obs.table_types);
    merge_counts(&mut summary.archive_analysis_classes, &obs.analysis_classes);
    merge_counts(&mut summary.archive_csv_header_probe, &obs.csv_header_probe);
    merge_counts(&mut summary.archive_x_vs_row_titles_probe, &obs.x_vs_row_titles_probe);
    merge_counts(&mut summary.archive_analysis_result_shapes, &obs.analysis_result_shapes);
    summary.archive_files_with_analysis_params += usize::from(obs.has_analysis_params_json);
    summary.archive_files_with_graph_previews += usize::from(obs.has_graph_previews);
    summary.archive_files_with_exclusions += usize::from(obs.has_exclusions_key);
    summary.archive_files_with_info_sheets += usize::from(obs.has_info_sheets);
    summary.archive_high_low_probe.merge(&obs.high_low_probe);
    summary.archive_cv_probe.merge(&obs.zip_cv_probe);

    let mut features = BTreeSet::new();
    for k in obs.document_json_keys.keys() {
        features.insert(format!("key:document.json:{k}"));
    }
    for tpl in obs.path_templates.keys() {
        features.insert(format!("zip_path:{tpl}"));
    }
    for fmt in obs.data_formats.keys() {
        features.insert(format!("dataFormat:{fmt}"));
    }
    profile_builder.record_file(&obs.file_id, &obs.record_id, &features, &BTreeMap::new());
}

pub(super) fn class_mapping_status(foreign_class: &str) -> &'static str {
    let mut matched = curvebook_format::VERIFIED_ANALYSIS_DESIGNS.iter().filter(|vd| vd.foreign_class.eq_ignore_ascii_case(foreign_class)).peekable();
    let Some(first) = matched.next() else {
        return "Unverified";
    };
    let whole_class = matched.peek().is_none()
        && first.experimental_design.is_none()
        && first.tail == curvebook_format::DesignTail::NotApplicable
        && first.post_test_family.is_none()
        && first.post_test.is_none();
    if whole_class { "Verified" } else { "PartiallyVerified" }
}

pub(crate) fn seed_analysis_mapping_diagnostics(map: &mut BTreeMap<String, AnalysisClassDiagnosticSummary>) {
    use curvebook_format::ANALYSIS_MAPPINGS;
    for row in ANALYSIS_MAPPINGS {
        let status = class_mapping_status(row.foreign_class);
        map.entry(row.foreign_class.to_owned()).or_insert_with(|| AnalysisClassDiagnosticSummary {
            mapping_status: status.to_owned(),
            curvebook_kind: row.curvebook_kind_label.to_owned(),
            ..AnalysisClassDiagnosticSummary::default()
        });
    }
}

fn record_import_error(fmt: InteropFormat, err: &curvebook_format::FormatError, known_corrupt: bool, pipeline: &mut EnginePipelineSummary) {
    pipeline.import_err += 1;
    bump_count(&mut pipeline.parse_failure_classes, format!("{}:{}", fmt.label(), format_error_class(err)));
    let subcls = format!("{}:{}", fmt.label(), format_error_subclass(err));
    bump_count(&mut pipeline.parse_failure_subclasses, subcls.clone());
    let (import_err, safety_err, corrupt_err, valid_err) = match fmt {
        InteropFormat::Pzfx => (
            &mut pipeline.pzfx_import_err,
            &mut pipeline.pzfx_safety_cap_err,
            &mut pipeline.pzfx_known_corrupt_err,
            &mut pipeline.pzfx_valid_import_err,
        ),
        InteropFormat::ZipArchive => (
            &mut pipeline.archive_import_err,
            &mut pipeline.archive_safety_cap_err,
            &mut pipeline.archive_known_corrupt_err,
            &mut pipeline.archive_valid_import_err,
        ),
        InteropFormat::BinaryPzf => return,
    };
    *import_err += 1;
    if is_documented_safety_cap_error(err) {
        *safety_err += 1;
        bump_count(&mut pipeline.safety_cap_refusal_classes, subcls);
    } else if known_corrupt {
        *corrupt_err += 1;
        bump_count(&mut pipeline.corrupt_file_classes, subcls);
    } else {
        *valid_err += 1;
    }
}

fn record_roundtrip_error(stage: &str, err: &curvebook_format::FormatError, pipeline: &mut EnginePipelineSummary) {
    pipeline.curvebook_roundtrip_err += 1;
    let cls = format!("{stage}:{}", format_error_subclass(err));
    bump_count(&mut pipeline.curvebook_roundtrip_err_classes, cls.clone());
    if is_documented_safety_cap_error(err) {
        pipeline.curvebook_roundtrip_safety_cap_err += 1;
        bump_count(&mut pipeline.safety_cap_refusal_classes, format!(".curvebook:{cls}"));
    } else {
        pipeline.curvebook_roundtrip_unexpected_err += 1;
    }
}

pub(super) fn collect_warned_insufficient(
    warnings: &[curvebook_format::PzfxExportWarning],
    mut hist: Option<&mut BTreeMap<String, usize>>,
) -> BTreeSet<String> {
    use curvebook_format::PzfxExportWarningKind;

    let mut out = BTreeSet::new();
    for w in warnings {
        if w.kind == PzfxExportWarningKind::InsufficientCorpusCoverage
            && let Some(feat) = extract_backtick_feature(&w.message)
        {
            if let Some(ref mut map) = hist {
                bump_key(map, &feat);
            }
            out.insert(feat);
        }
    }
    out
}

fn run_pzfx_reexport_check(
    doc: &curvebook_doc::ProjectDocument,
    pipeline: &mut EnginePipelineSummary,
    reexported_pzfx_candidates: &mut Vec<(CandidateStructure, BTreeSet<String>)>,
) {
    use curvebook_format::{compare_pzfx_data_layer, export_pzfx_bytes, import_pzfx_bytes};

    let export_rep = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| export_pzfx_bytes(doc))) {
        Err(_) => {
            pipeline.pzfx_export_panics += 1;
            return;
        }
        Ok(Err(_)) => {
            pipeline.pzfx_export_err += 1;
            return;
        }
        Ok(Ok(rep)) => rep,
    };
    pipeline.pzfx_export_ok += 1;
    for w in &export_rep.warnings {
        bump_count(&mut pipeline.pzfx_export_warning_kinds, format!("{:?}", w.kind));
    }
    let warned_insufficient = collect_warned_insufficient(&export_rep.warnings, Some(&mut pipeline.pzfx_export_insufficient_features));
    for group in &export_rep.preflight.dropped {
        bump_count(&mut pipeline.pzfx_export_dropped_kinds, format!("{:?}", group.kind));
    }
    if let Some(reexp_obs) = observe_pzfx_bytes(&export_rep.bytes, "reexport", "unix:0", "reexport", "reexport:0", "internal") {
        reexported_pzfx_candidates.push((candidate_from_pzfx_observation(&reexp_obs), warned_insufficient));
    }

    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| import_pzfx_bytes(&export_rep.bytes))) {
        Err(_) => pipeline.pzfx_reimport_panics += 1,
        Ok(Err(err)) => {
            pipeline.pzfx_reimport_err += 1;
            bump_count(&mut pipeline.pzfx_reimport_err_classes, format_error_subclass(&err));
        }
        Ok(Ok(reimported)) => {
            pipeline.pzfx_reimport_ok += 1;
            let diff = compare_pzfx_data_layer(doc, &reimported.document);
            pipeline.pzfx_reexport_tables_compared = pipeline.pzfx_reexport_tables_compared.saturating_add(diff.tables_compared);
            pipeline.pzfx_reexport_cells_compared = pipeline.pzfx_reexport_cells_compared.saturating_add(diff.cells_compared);
            pipeline.pzfx_reexport_info_sheets_compared = pipeline.pzfx_reexport_info_sheets_compared.saturating_add(diff.info_sheets_compared);
            if diff.is_identical() {
                pipeline.pzfx_reexport_identical += 1;
            } else {
                pipeline.pzfx_reexport_diff_files += 1;
                pipeline.pzfx_reexport_diffs_total = pipeline.pzfx_reexport_diffs_total.saturating_add(diff.differences.len());
                for d in &diff.differences {
                    let cls = classify_pzfx_diff_location(&d.location);
                    let subcls = classify_pzfx_diff_subclass(&cls, &d.expected, &d.actual);
                    bump_count(&mut pipeline.pzfx_reexport_diff_classes, cls);
                    bump_count(&mut pipeline.pzfx_reexport_diff_subclasses, subcls);
                }
            }
        }
    }
}

pub(crate) struct PipelineFileInput<'a> {
    pub(crate) fmt: InteropFormat,
    pub(crate) bytes: &'a [u8],
    pub(crate) observed_cache: Option<&'a ObservedArchiveCache>,
    pub(crate) record_id: &'a str,
    pub(crate) known_corrupt: bool,
}

pub(crate) struct PipelineRunOutputs<'a> {
    pub(crate) pipeline: &'a mut EnginePipelineSummary,
    pub(crate) durations_ms: &'a mut Vec<u64>,
    pub(crate) reexported_pzfx_candidates: &'a mut Vec<(CandidateStructure, BTreeSet<String>)>,
}

pub(crate) fn run_engine_pipeline_for_file(input: PipelineFileInput<'_>, outputs: &mut PipelineRunOutputs<'_>) {
    let PipelineFileInput { fmt, bytes, observed_cache, record_id, known_corrupt } = input;
    let PipelineRunOutputs { pipeline, durations_ms, reexported_pzfx_candidates } = outputs;
    use curvebook_doc::TableArchetype;
    use curvebook_format::{FormatError, ImportWarningKind, import_prism_bytes, import_pzfx_bytes, open_project_bytes, save_project_bytes};

    pipeline.attempted += 1;
    let start = std::time::Instant::now();
    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match fmt {
        InteropFormat::Pzfx => import_pzfx_bytes(bytes),
        InteropFormat::ZipArchive => import_prism_bytes(bytes),
        InteropFormat::BinaryPzf => Err(FormatError::UnsupportedFormat { reason: String::from("binary") }),
    }));
    durations_ms.push(u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX));

    let report = match res {
        Err(_) => {
            pipeline.panics += 1;
            match fmt {
                InteropFormat::Pzfx => pipeline.pzfx_panics += 1,
                InteropFormat::ZipArchive => pipeline.archive_panics += 1,
                InteropFormat::BinaryPzf => {}
            }
            return;
        }
        Ok(Err(err)) => {
            record_import_error(fmt, &err, known_corrupt, pipeline);
            return;
        }
        Ok(Ok(rep)) => rep,
    };

    pipeline.import_ok += 1;
    match fmt {
        InteropFormat::Pzfx => pipeline.pzfx_import_ok += 1,
        InteropFormat::ZipArchive => pipeline.archive_import_ok += 1,
        InteropFormat::BinaryPzf => {}
    }

    for w in &report.warnings {
        let kind_label = format!("{:?}", w.kind);
        bump_count(&mut pipeline.warning_kinds, kind_label.clone());
        if matches!(
            w.kind,
            ImportWarningKind::IgnoredSection
                | ImportWarningKind::UnsupportedAnalysis
                | ImportWarningKind::UnsupportedEquation
                | ImportWarningKind::UnsupportedGraphOrLayout
                | ImportWarningKind::UnsupportedScript
                | ImportWarningKind::UnsupportedChunk
                | ImportWarningKind::UnsupportedTableType
        ) {
            bump_count(&mut pipeline.dropped_sections, kind_label);
        }
    }

    for ds in &report.document.data_sheets {
        bump_count(&mut pipeline.archetypes, format!("{:?}", ds.archetype.kind()));
        let mode = match &ds.archetype {
            TableArchetype::Xy(t) => Some(t.y_subcolumn_mode),
            TableArchetype::Column(t) => Some(t.subcolumn_mode),
            TableArchetype::Grouped(t) => Some(t.subcolumn_mode),
            _ => None,
        };
        if let Some(m) = mode {
            bump_count(&mut pipeline.subcolumn_modes, format!("{m:?}"));
        }
    }

    // Step 4 & §6.2: `.pzfx` export -> re-import -> data-layer fidelity + §6.3 candidate capture.
    if fmt == InteropFormat::Pzfx {
        run_pzfx_reexport_check(&report.document, pipeline, reexported_pzfx_candidates);
    }

    // §6.2 & Step 7 for `.prism`: CSV/JSON data-layer fidelity + cached-result diagnostic comparison.
    if fmt == InteropFormat::ZipArchive {
        verify_archive_data_layer_and_analyses(bytes, observed_cache, record_id, &report, pipeline);
    }

    // Step 5: Promoted-analysis finalization + engine recalculation + rebuilt `.prism` graph preflight.
    let mut session_for_graphs: Option<curvebook_engine::Session> = None;
    let mut finalized_doc_storage: Option<curvebook_doc::ProjectDocument> = None;
    let recalc_res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut working_doc = report.document.clone();
        let mut working_warnings = report.warnings.clone();
        let finalize_res =
            curvebook_engine::services::finalize_promoted_imported_analyses(&mut working_doc, &report.promoted_analyses, &mut working_warnings, None);
        let mut session = curvebook_engine::Session::from_document(working_doc);
        let res = finalize_res.and_then(|_| session.recalculate_all());
        (res, session)
    }));
    match recalc_res {
        Ok((Ok(()), session)) => {
            pipeline.engine_recalc_ok += 1;
            finalized_doc_storage = Some(session.document().clone());
            session_for_graphs = Some(session);
        }
        Ok((Err(_), _)) | Err(_) => pipeline.engine_recalc_err += 1,
    }

    let doc_after_step5 = finalized_doc_storage.as_ref().unwrap_or(&report.document);
    if fmt == InteropFormat::ZipArchive && !doc_after_step5.graph_sheets.is_empty() {
        check_rebuilt_archive_graphs(doc_after_step5, session_for_graphs.as_mut(), pipeline);
    }

    // Step 6: Native `.curvebook` round-trip across all document sheet collections and image assets.
    match save_project_bytes(doc_after_step5) {
        Ok(saved) => match open_project_bytes(&saved) {
            Ok(reopened) => {
                if reopened.data_sheets == doc_after_step5.data_sheets
                    && reopened.graph_sheets == doc_after_step5.graph_sheets
                    && reopened.result_sheets == doc_after_step5.result_sheets
                    && reopened.info_sheets == doc_after_step5.info_sheets
                    && reopened.layout_sheets == doc_after_step5.layout_sheets
                    && reopened.image_assets == doc_after_step5.image_assets
                    && reopened.active_sheet_id == doc_after_step5.active_sheet_id
                {
                    pipeline.curvebook_roundtrip_ok += 1;
                } else {
                    pipeline.curvebook_roundtrip_diffs += 1;
                }
            }
            Err(err) => record_roundtrip_error("open", &err, pipeline),
        },
        Err(err) => record_roundtrip_error("save", &err, pipeline),
    }
}

fn check_rebuilt_archive_graphs(
    doc: &curvebook_doc::ProjectDocument,
    mut session: Option<&mut curvebook_engine::Session>,
    pipeline: &mut EnginePipelineSummary,
) {
    pipeline.archive_graphs_rebuilt_files += 1;
    for gs in &doc.graph_sheets {
        pipeline.archive_graphs_rebuilt += 1;
        bump_count(&mut pipeline.archive_graphs_rebuilt_by_kind, format!("{:?}", gs.spec.kind));
        pipeline.archive_graph_annotations_imported = pipeline.archive_graph_annotations_imported.saturating_add(gs.spec.annotations.len());
        if let Some(ref mut active_session) = session {
            let sheet_id = gs.id.as_str().to_owned();
            let pf = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                active_session.execute("graph.preflightCheck", json!({ "sheet_id": sheet_id }))
            }));
            match pf {
                Ok(Ok(_)) => pipeline.archive_graphs_preflight_ok += 1,
                Ok(Err(_)) => pipeline.archive_graphs_preflight_err += 1,
                Err(_) => pipeline.archive_graphs_preflight_panics += 1,
            }
        }
    }
}

pub(crate) fn is_documented_safety_cap_error(err: &curvebook_format::FormatError) -> bool {
    use curvebook_doc::DocError;
    use curvebook_format::FormatError;

    match err {
        FormatError::FileTooLarge { .. }
        | FormatError::XmlLimitExceeded { .. }
        | FormatError::XmlDepthExceeded { .. }
        | FormatError::ZipBomb { .. } => true,
        FormatError::XmlParse { .. } => format_error_subclass(err) == "XmlParse:limit_exceeded",
        FormatError::CsvParse { .. } => format_error_subclass(err) == "CsvParse:limit_exceeded",
        FormatError::Doc(doc_err) => match doc_err {
            DocError::TooManyRows { .. }
            | DocError::TooManyDataSets { .. }
            | DocError::TooManySubcolumns { .. }
            | DocError::TooManyCells { .. }
            | DocError::ProjectCellTextTooLarge { .. }
            | DocError::TooManySheets { .. }
            | DocError::TooManyLayoutItems { .. }
            | DocError::TooManyImageAssets { .. }
            | DocError::ImageAssetsTooLarge { .. } => true,
            DocError::EmptyIdentifier
            | DocError::InvalidIdentifier { .. }
            | DocError::TitleTooLong { .. }
            | DocError::InvalidSubcolumnCount { .. }
            | DocError::IncompatibleSubcolumnMode { .. }
            | DocError::SheetFrozen { .. }
            | DocError::CellOutOfBounds { .. }
            | DocError::InvalidCellValue { .. }
            | DocError::InvalidGraphSpec { .. }
            | DocError::InvalidLayoutSpec { .. }
            | DocError::InvalidResultSheet { .. }
            | DocError::InvalidImageAsset { .. }
            | DocError::InvalidInfoSheet { .. }
            | DocError::InvalidFloatingNote { .. }
            | DocError::InvalidAnalysisSpec { .. }
            | DocError::SheetNotFound { .. }
            | DocError::SheetIndexOutOfBounds { .. }
            | DocError::DuplicateSheetId { .. }
            | DocError::InvalidConfidenceLevel { .. }
            | DocError::InvalidAxisSegments { .. }
            | DocError::InvalidAxisSegmentOrder { .. }
            | DocError::IncompatibleRetargetTable { .. } => false,
        },
        FormatError::Io(_)
        | FormatError::Json(_)
        | FormatError::InvalidZip { .. }
        | FormatError::UnsupportedZip64 { .. }
        | FormatError::CorruptCrc { .. }
        | FormatError::UnsupportedCompression { .. }
        | FormatError::UnsafePath { .. }
        | FormatError::DuplicateEntry { .. }
        | FormatError::MissingArchiveEntry { .. }
        | FormatError::UnsupportedSchemaVersion { .. }
        | FormatError::InvalidArchiveKind { .. }
        | FormatError::DependencyCycle { .. }
        | FormatError::NonFiniteFloat { .. }
        | FormatError::UnsupportedFormat { .. }
        | FormatError::InvalidPipeline { .. }
        | FormatError::ExportRefused { .. }
        | FormatError::InvalidJournal { .. }
        | FormatError::LeaseContention { .. }
        | FormatError::JournalLimitExceeded { .. }
        | FormatError::WorksheetRangeExceeded { .. }
        | FormatError::ReadOnlyTarget { .. }
        | FormatError::ModifiedExternally { .. } => false,
    }
}

pub(super) fn classify_pzfx_diff_subclass(cls: &str, expected: &str, actual: &str) -> String {
    if cls == "data.x_mode" {
        return if expected.starts_with("DateOrElapsedTime") && actual.starts_with("DateOrElapsedTime") {
            String::from("data.x_mode:date_elapsed_unit_label")
        } else {
            String::from("data.x_mode:variant_change")
        };
    }
    if expected.trim() == actual.trim() {
        return format!("{cls}:leading_or_trailing_ws");
    }
    if expected.replace("\r\n", "\n") == actual.replace("\r\n", "\n") {
        return format!("{cls}:crlf_vs_lf");
    }
    if expected.is_empty() && !actual.is_empty() {
        return format!("{cls}:empty_became_non_empty");
    }
    if !expected.is_empty() && actual.is_empty() {
        return format!("{cls}:non_empty_became_empty");
    }
    let has_markup_trigger = |s: &str| s.contains('*') || s.contains('$') || s.contains('^') || s.contains('~') || s.contains('\\');
    if has_markup_trigger(expected) || has_markup_trigger(actual) {
        return format!("{cls}:markup_or_escape_roundtrip");
    }
    if expected.contains('\n') || actual.contains('\n') {
        return format!("{cls}:multiline_newline_diff");
    }
    format!("{cls}:other_text_diff")
}

pub(crate) fn format_error_subclass(err: &curvebook_format::FormatError) -> String {
    use curvebook_doc::DocError;
    use curvebook_format::FormatError;

    match err {
        FormatError::Doc(de) => {
            let sub = match de {
                DocError::EmptyIdentifier => "EmptyIdentifier",
                DocError::InvalidIdentifier { .. } => "InvalidIdentifier",
                DocError::TooManyRows { .. } => "TooManyRows",
                DocError::TooManyDataSets { .. } => "TooManyDataSets",
                DocError::TooManySubcolumns { .. } => "TooManySubcolumns",
                DocError::TooManyCells { .. } => "TooManyCells",
                DocError::ProjectCellTextTooLarge { .. } => "ProjectCellTextTooLarge",
                DocError::TooManyLayoutItems { .. } => "TooManyLayoutItems",
                DocError::TooManySheets { .. } => "TooManySheets",
                DocError::TooManyImageAssets { .. } => "TooManyImageAssets",
                DocError::ImageAssetsTooLarge { .. } => "ImageAssetsTooLarge",
                DocError::TitleTooLong { .. } => "TitleTooLong",
                DocError::InvalidSubcolumnCount { .. } => "InvalidSubcolumnCount",
                DocError::IncompatibleSubcolumnMode { .. } => "IncompatibleSubcolumnMode",
                DocError::SheetFrozen { .. } => "SheetFrozen",
                DocError::CellOutOfBounds { .. } => "CellOutOfBounds",
                DocError::InvalidCellValue { .. } => "InvalidCellValue",
                DocError::InvalidGraphSpec { .. } => "InvalidGraphSpec",
                DocError::InvalidLayoutSpec { .. } => "InvalidLayoutSpec",
                DocError::InvalidResultSheet { .. } => "InvalidResultSheet",
                DocError::InvalidImageAsset { .. } => "InvalidImageAsset",
                DocError::InvalidInfoSheet { .. } => "InvalidInfoSheet",
                DocError::InvalidFloatingNote { .. } => "InvalidFloatingNote",
                DocError::InvalidAnalysisSpec { .. } => "InvalidAnalysisSpec",
                DocError::SheetNotFound { .. } => "SheetNotFound",
                DocError::SheetIndexOutOfBounds { .. } => "SheetIndexOutOfBounds",
                DocError::DuplicateSheetId { .. } => "DuplicateSheetId",
                DocError::InvalidConfidenceLevel { .. } => "InvalidConfidenceLevel",
                DocError::InvalidAxisSegments { .. } => "InvalidAxisSegments",
                DocError::InvalidAxisSegmentOrder { .. } => "InvalidAxisSegmentOrder",
                DocError::IncompatibleRetargetTable { .. } => "IncompatibleRetargetTable",
            };
            format!("Doc:{sub}")
        }
        FormatError::ZipBomb { reason } => {
            let low = reason.to_ascii_lowercase();
            let sub = if low.contains("entries") || low.contains("entry count") {
                "entry_count_cap"
            } else if low.contains("ratio") {
                "compression_ratio_cap"
            } else if low.contains("total") || low.contains("uncompressed") || low.contains("budget") {
                "uncompressed_bytes_cap"
            } else if low.contains("entry `") || low.contains("per-entry") {
                "entry_size_cap"
            } else {
                "other"
            };
            format!("ZipBomb:{sub}")
        }
        FormatError::XmlParse { reason, .. } => {
            let low = reason.to_ascii_lowercase();
            let sub = if low.contains("entity") || low.contains("character reference") || low.contains("amp") {
                "entity_or_charref"
            } else if low.contains("unclosed") || low.contains("eof") || low.contains("unexpected end") {
                "unclosed_or_eof"
            } else if low.contains("mismatch") || low.contains("closing") {
                "mismatched_tag"
            } else if low.contains("control") || low.contains("invalid char") || low.contains("utf") || low.contains("encoding") {
                "invalid_char_or_encoding"
            } else if low.contains("attr") || low.contains("quote") {
                "attribute_syntax"
            } else if low.starts_with("malformed xml")
                || low.contains("ill-formed")
                || low.contains("does not match")
                || low.contains("not closed")
                || low.contains("not found before end")
                || low.contains("unexpected end tag")
                || low.contains("unexpected token")
                || low.contains("syntax")
            {
                "xml_malformed"
            } else if low.contains("exceed")
                || low.contains("limit")
                || low.contains("maximum")
                || low.contains("node count")
                || low.contains("too many nodes")
                || low.contains("max_bytes")
                || low.contains("max_nodes")
            {
                "limit_exceeded"
            } else {
                "other_syntax"
            };
            format!("XmlParse:{sub}")
        }
        FormatError::CsvParse { reason, .. } => {
            let low = reason.to_ascii_lowercase();
            let sub = if low.contains("quote") {
                "quote_syntax"
            } else if low.contains("limit") || low.contains("max") || low.contains("budget") {
                "limit_exceeded"
            } else {
                "other_syntax"
            };
            format!("CsvParse:{sub}")
        }
        FormatError::FileTooLarge { .. } => String::from("FileTooLarge"),
        other => String::from(format_error_class(other)),
    }
}
