//! Step 7 `.prism` cached-result diagnostic comparison per `analysisClass`.

use std::collections::BTreeMap;

use serde_json::Value;

use super::pipeline::{class_mapping_status, classify_blocking_option};
use crate::observe::ObservedArchiveCache;
use crate::report::{AnalysisClassDiagnosticSummary, EnginePipelineSummary};
use crate::{bump_count, bump_key, merge_counts};

pub(crate) fn resolve_transform_output_dataset_indices(
    sheet_obj: &serde_json::Map<String, Value>,
    source_uid: Option<&str>,
    selected_data_sets: &[usize],
    positions: &curvebook_format::ExternalDataSetPositions,
    cached_y_count: usize,
) -> Vec<usize> {
    if !selected_data_sets.is_empty() && selected_data_sets.len() == cached_y_count {
        return selected_data_sets.to_vec();
    }
    if let Some(src) = source_uid
        && let Some(items) = sheet_obj.get("inputDataSets").and_then(Value::as_array)
    {
        let mapped: Vec<usize> = items
            .iter()
            .filter_map(|item| item.as_str().or_else(|| item.get("uid").and_then(Value::as_str)))
            .filter_map(|uid| positions.get(uid).and_then(|(owner, pos)| (owner == src).then_some(*pos)))
            .collect();
        if mapped.len() == cached_y_count {
            return mapped;
        }
    }
    (0..cached_y_count).collect()
}
/// Per-archive lookup tables shared by the analysis diagnostics pass.
pub(super) struct ArchiveSourceMaps<'a> {
    pub(super) data_uid_to_sheet_id: &'a BTreeMap<String, curvebook_doc::SheetId>,
    pub(super) data_set_positions: &'a curvebook_format::ExternalDataSetPositions,
}

fn read_analysis_json<'a>(
    zip_index: &mut curvebook_format::zip::ZipIndex<'_>,
    id_index: &curvebook_format::prism::schema::ArchiveIdIndex,
    observed_cache: Option<&'a ObservedArchiveCache>,
    analysis_uid: &str,
    filename: &str,
) -> Option<std::borrow::Cow<'a, Value>> {
    let curvebook_format::prism::schema::IdLookup::Found(path) = id_index.find_analysis_entry(analysis_uid, filename) else {
        return None;
    };
    if let Some(val) = observed_cache.and_then(|c| c.json_entries.get(&path)) {
        return Some(std::borrow::Cow::Borrowed(val));
    }
    let bytes = zip_index.read_entry(&path).ok()??;
    let clean = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&bytes);
    serde_json::from_slice::<Value>(clean).ok().map(std::borrow::Cow::Owned)
}

fn record_blocked_analysis(
    diag_entry: &mut AnalysisClassDiagnosticSummary,
    variant_label: String,
    design_key: curvebook_format::AnalysisDesignKey,
    reasons: &[String],
) {
    diag_entry.translated_blocked += 1;
    diag_entry.variant_mut(variant_label, design_key).translated_blocked += 1;
    for opt in reasons {
        bump_count(&mut diag_entry.blocking_reason_classes, classify_blocking_option(opt));
    }
}

pub(super) struct ArchiveDiagnosticsContext<'a> {
    pub(super) id_index: &'a curvebook_format::prism::schema::ArchiveIdIndex,
    pub(super) observed_cache: Option<&'a ObservedArchiveCache>,
    pub(super) doc_index: &'a curvebook_format::prism::schema::ExternalDocumentIndex,
    pub(super) source_maps: &'a ArchiveSourceMaps<'a>,
    pub(super) imported_doc: &'a curvebook_doc::ProjectDocument,
    pub(super) record_id: &'a str,
}

pub(super) fn run_archive_analysis_diagnostics(
    zip_index: &mut curvebook_format::zip::ZipIndex<'_>,
    ctx: &ArchiveDiagnosticsContext<'_>,
    pipeline: &mut EnginePipelineSummary,
) {
    let ArchiveDiagnosticsContext { id_index, observed_cache, doc_index, source_maps, imported_doc, record_id } = *ctx;
    use curvebook_doc::{AnalysisSpec, ProjectDocument, ResultSheet, ResultStatus, SheetId};
    use curvebook_format::{
        CACHED_SCALAR_LINKS, CachedTransformTable, cached_values_for_link, check_control_in_selection, check_source_sheet_option_compatibility,
        compare_recomputed_against_cached_results, compare_recomputed_transform_against_cached_table, count_analyzable_finite_cells,
        extract_analysis_design_key, find_analysis_mapping, load_cached_transform_table, primary_input_data_sheet_uid, resolve_selected_data_sets,
        translate_analysis_parameters,
    };

    for analysis_uid in &doc_index.analysis_sheet_ids {
        let Some(sheet_val) = read_analysis_json(zip_index, id_index, observed_cache, analysis_uid, "sheet.json") else {
            continue;
        };
        let Some(sheet_obj) = sheet_val.as_object() else {
            continue;
        };

        let raw_class = sheet_obj.get("analysisClass").and_then(Value::as_str).unwrap_or("UNKNOWN").trim();
        let class_key = if raw_class.is_empty() { String::from("UNKNOWN") } else { raw_class.to_owned() };
        let mapping_row = find_analysis_mapping(&class_key);
        let diag_key = mapping_row.map_or_else(|| class_key.clone(), |r| r.foreign_class.to_owned());

        let diag_entry = pipeline.archive_analysis_diagnostics.entry(diag_key).or_insert_with(|| {
            let (status, kind_label) = match mapping_row {
                Some(row) => (class_mapping_status(row.foreign_class), row.curvebook_kind_label),
                None => ("Unmapped", "<unmapped>"),
            };
            AnalysisClassDiagnosticSummary {
                mapping_status: status.to_owned(),
                curvebook_kind: kind_label.to_owned(),
                ..AnalysisClassDiagnosticSummary::default()
            }
        });
        diag_entry.analyses_observed += 1;

        let Some(row) = mapping_row else {
            continue;
        };

        let Some(params_val) = read_analysis_json(zip_index, id_index, observed_cache, analysis_uid, "parameters.json") else {
            diag_entry.translated_blocked += 1;
            bump_key(&mut diag_entry.blocking_reason_classes, "missing_parameters_json");
            continue;
        };
        let design_key = extract_analysis_design_key(&class_key, &params_val);
        let variant_label = design_key.canonical_label();
        let Some(mut translated) = translate_analysis_parameters(&class_key, &params_val) else {
            continue;
        };
        let source_uid = primary_input_data_sheet_uid(sheet_obj, source_maps.data_uid_to_sheet_id);
        let selected_data_sets = match resolve_selected_data_sets(sheet_obj, source_uid, source_maps.data_set_positions) {
            Ok(sel) => sel,
            Err(reason) => {
                translated.blocking_options.push(reason);
                Vec::new()
            }
        };
        if let Err(reason) = check_control_in_selection(&translated.kind, &selected_data_sets) {
            translated.blocking_options.push(reason);
        }
        if !translated.blocking_options.is_empty() {
            record_blocked_analysis(diag_entry, variant_label, design_key, &translated.blocking_options);
            continue;
        }
        diag_entry.translated_clean += 1;

        // Resolve the primary input DataSheet exactly as the importer does.
        let source_ds = source_uid
            .and_then(|uid| source_maps.data_uid_to_sheet_id.get(uid))
            .and_then(|sid| imported_doc.data_sheet(sid))
            .filter(|ds| translated.kind.is_compatible_with(ds.archetype.kind()));
        let Some(source_ds) = source_ds else {
            diag_entry.incompatible_or_unresolved_source += 1;
            continue;
        };
        if let Err(reason) = check_source_sheet_option_compatibility(&class_key, &params_val, source_ds) {
            diag_entry.translated_clean = diag_entry.translated_clean.saturating_sub(1);
            record_blocked_analysis(diag_entry, variant_label, design_key, &[reason]);
            continue;
        }

        let is_transform_table = class_key.eq_ignore_ascii_case("TRNSFORM") || class_key.eq_ignore_ascii_case("NORMALIZE");
        let cached_transform_table =
            if is_transform_table { load_cached_transform_table(zip_index, id_index, analysis_uid, sheet_obj).ok().flatten() } else { None };
        let results_val =
            read_analysis_json(zip_index, id_index, observed_cache, analysis_uid, "results.json").map_or(Value::Null, std::borrow::Cow::into_owned);
        let cached_link_values: usize = if let Some(ref tbl) = cached_transform_table {
            CachedTransformTable::finite_value_count(tbl)
        } else {
            CACHED_SCALAR_LINKS
                .iter()
                .filter(|l| l.foreign_class.eq_ignore_ascii_case(&class_key))
                .map(|l| cached_values_for_link(l, &results_val).len())
                .sum()
        };
        diag_entry.cached_scalars_total = diag_entry.cached_scalars_total.saturating_add(cached_link_values);

        let recompute_outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<ResultSheet, String> {
            let mut tmp_doc = ProjectDocument::new("Diagnostic").map_err(|e| e.to_string())?;
            if let Some(info_id) = &source_ds.info_sheet_id
                && let Some(info) = imported_doc.info_sheet(info_id)
            {
                tmp_doc.add_info_sheet(info.clone()).map_err(|e| e.to_string())?;
            }
            tmp_doc.add_data_sheet(source_ds.clone()).map_err(|e| e.to_string())?;
            let mut spec = AnalysisSpec::new("diag-res", source_ds.id.clone(), translated.kind.clone()).map_err(|e| e.to_string())?;
            spec.selected_data_sets = selected_data_sets.clone();
            let rs = ResultSheet::new(spec).map_err(|e| e.to_string())?;
            tmp_doc.add_result_sheet(rs).map_err(|e| e.to_string())?;
            let _ = curvebook_engine::dag::recalculate_project_with_report(&mut tmp_doc).map_err(|e| e.to_string())?;
            tmp_doc.result_sheet(&SheetId::new("diag-res")).cloned().ok_or_else(|| String::from("missing diagnostic result sheet"))
        }));

        match recompute_outcome {
            Err(_) => {
                diag_entry.recompute_panics += 1;
                diag_entry.variant_mut(variant_label, design_key).recompute_panics += 1;
            }
            Ok(Ok(recomputed)) if recomputed.status == ResultStatus::UpToDate => {
                diag_entry.recomputed_ok += 1;
                let recomputed_val_count = if is_transform_table { count_analyzable_finite_cells(&recomputed) } else { recomputed.scalars.len() };
                diag_entry.recomputed_scalars_total = diag_entry.recomputed_scalars_total.saturating_add(recomputed_val_count);
                let cmp = if let Some(ref tbl) = cached_transform_table {
                    let out_indices = resolve_transform_output_dataset_indices(
                        sheet_obj,
                        source_uid,
                        &selected_data_sets,
                        source_maps.data_set_positions,
                        tbl.y_data_sets.len(),
                    );
                    compare_recomputed_transform_against_cached_table(&recomputed, tbl, &out_indices, row.absolute_tolerance, row.relative_tolerance)
                } else {
                    compare_recomputed_against_cached_results(&recomputed, &class_key, &results_val, row.absolute_tolerance, row.relative_tolerance)
                };
                let pw_agreed = cmp.pairwise_compared_count.saturating_sub(cmp.pairwise_disagreements);
                let variant = diag_entry.variant_mut(variant_label, design_key);
                variant.recomputed_ok += 1;
                variant.pairwise_compared = variant.pairwise_compared.saturating_add(cmp.pairwise_compared_count);
                variant.pairwise_agreed = variant.pairwise_agreed.saturating_add(pw_agreed);
                if cmp.compared_count > 0 {
                    variant.analyses_compared += 1;
                    variant.source_records_compared.insert(record_id.to_owned());
                    if cmp.disagreements.is_empty() {
                        variant.analyses_fully_agreed += 1;
                    }
                } else if cached_link_values > 0 {
                    variant.cached_uncompared += 1;
                }
                for d in &cmp.disagreements {
                    bump_key(&mut variant.disagreed_scalar_keys, &d.key);
                }
                merge_counts(&mut diag_entry.compared_scalar_keys, &cmp.compared_by_key);
                diag_entry.scalars_compared = diag_entry.scalars_compared.saturating_add(cmp.compared_count);
                diag_entry.scalars_disagreed = diag_entry.scalars_disagreed.saturating_add(cmp.disagreements.len());
                diag_entry.scalars_agreed = diag_entry.scalars_agreed.saturating_add(cmp.compared_count.saturating_sub(cmp.disagreements.len()));
                diag_entry.pairwise_compared = diag_entry.pairwise_compared.saturating_add(cmp.pairwise_compared_count);
                diag_entry.pairwise_agreed = diag_entry.pairwise_agreed.saturating_add(pw_agreed);
                for d in &cmp.disagreements {
                    bump_key(&mut diag_entry.disagreed_scalar_keys, &d.key);
                }
            }
            Ok(Err(_) | Ok(_)) => {
                diag_entry.recomputed_failed += 1;
                diag_entry.variant_mut(variant_label, design_key).recomputed_failed += 1;
            }
        }
    }
}
