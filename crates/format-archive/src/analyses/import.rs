use std::collections::{BTreeMap, HashSet};

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, ConfidenceLevel, ProjectDocument, ResultCell, ResultSheet, ResultTab, ResultTabKind, SheetId, default_column_label,
};
use curvebook_math::SafeClamp;

use crate::schema::{
    ArchiveIdIndex, ExternalDataSetJson, ExternalDataSheetJson, ExternalDocumentIndex, IdLookup, parse_archive_color, parse_rich_text_value,
    resolve_sheet_title,
};
use crate::schema_meta::import_analysis_floating_notes;
use curvebook_format_core::archive::{BoundedJsonOutcome, parse_bounded_json_outcome};
use curvebook_format_core::csv::{CsvOptions, parse_delimited_records};
use curvebook_format_core::error::{BoundedImportWarnings, FormatError, ImportWarning, ImportWarningKind};
use curvebook_format_core::zip::ZipIndex;
use curvebook_format_pzfx::{allocate_valid_unique_sheet_id, clamp_title};

use super::crosswalk::{ImportedAnalysisFallback, PromotedAnalysisRef, TranslatedAnalysis, extract_cached_analysis_reference_with_params};
use super::registry::{AnalysisVerificationStatus, find_analysis_mapping};
use super::transform_cache::extract_cached_scalars;
use super::translate::{check_control_in_selection, translate_analysis_parameters};
use super::{MAX_RESULT_TAB_COLS, MAX_RESULT_TAB_ROWS, MAX_TABS_PER_ANALYSIS, check_source_sheet_option_compatibility};

type JsonMap = serde_json::Map<String, serde_json::Value>;

/// Context passed into [`import_external_analyses`] to keep argument counts bounded.
pub(crate) struct AnalysisImportContext<'a> {
    pub id_index: &'a ArchiveIdIndex,
    pub doc_index: &'a ExternalDocumentIndex,
    pub data_uid_to_sheet_id: &'a BTreeMap<String, SheetId>,
    pub data_set_positions: &'a ExternalDataSetPositions,
    pub uid_to_sheet_id: &'a mut BTreeMap<String, SheetId>,
    pub used_ids: &'a mut HashSet<String>,
    pub warnings: &'a mut BoundedImportWarnings,
    pub promoted_analyses: &'a mut Vec<PromotedAnalysisRef>,
}

pub(super) struct LivePromotionRequest<'a> {
    pub(super) sid: &'a SheetId,
    pub(super) src_id: &'a SheetId,
    pub(super) analysis_uid: &'a str,
    pub(super) analysis_class: &'a str,
    pub(super) clamped_title: &'a str,
    pub(super) kind: &'a AnalysisKind,
    pub(super) confidence_level: Option<ConfidenceLevel>,
    pub(super) params_val: Option<&'a serde_json::Value>,
    pub(super) selected_data_sets: Vec<usize>,
    pub(super) sheet_obj: &'a JsonMap,
}

pub(super) fn build_promoted_live_analysis(
    zip_index: &mut ZipIndex<'_>,
    id_index: &ArchiveIdIndex,
    req: LivePromotionRequest<'_>,
    warnings: &mut BoundedImportWarnings,
) -> Result<(ResultSheet, PromotedAnalysisRef), FormatError> {
    let mut spec = AnalysisSpec::new(req.sid.clone(), req.src_id.clone(), req.kind.clone())?;
    if let Some(cl) = req.confidence_level {
        spec.confidence_level = cl;
    }
    spec.selected_data_sets = req.selected_data_sets;
    spec.set_custom_title(Some(req.clamped_title.to_owned()))?;
    let rs = ResultSheet::new(spec)?;

    let results_val = load_analysis_json(zip_index, id_index, req.analysis_uid, "results.json", warnings)?;
    let reference =
        results_val.as_ref().map(|rv| extract_cached_analysis_reference_with_params(req.analysis_class, req.params_val, rv)).unwrap_or_default();
    let fallback_tabs = import_result_tabs_3hop(zip_index, id_index, req.analysis_uid, req.sheet_obj, warnings)?;
    let fallback_scalars = results_val.as_ref().map(extract_cached_scalars).unwrap_or_default();
    let (abs_tol, rel_tol) =
        find_analysis_mapping(req.analysis_class).map(|row| (row.absolute_tolerance, row.relative_tolerance)).unwrap_or((1e-9, 1e-6));
    let original_kind_label = warnings
        .with_scratch(|buf| clamp_title(if req.analysis_class.is_empty() { "External analysis" } else { req.analysis_class }, req.sid.as_str(), buf));

    let promoted = PromotedAnalysisRef {
        sheet_id: rs.id.clone(),
        analysis_uid: req.analysis_uid.to_owned(),
        title: req.clamped_title.to_owned(),
        foreign_class: req.analysis_class.to_owned(),
        abs_tol,
        rel_tol,
        reference,
        fallback: ImportedAnalysisFallback { original_kind_label, tabs: fallback_tabs, scalars: fallback_scalars },
    };
    Ok((rs, promoted))
}

/// Import all listed `.prism` analyses: corpus-verified designs without blocking options become
/// live `ResultSheet`s (`ResultProvenance::Computed`) with transient [`PromotedAnalysisRef`]
/// entries; all other analyses import via the 3-hop `preferredResultSheet` chain as read-only
/// `ResultProvenance::Imported` snapshots.
pub(crate) fn import_external_analyses(
    zip_index: &mut ZipIndex<'_>,
    doc: &mut ProjectDocument,
    ctx: &mut AnalysisImportContext<'_>,
) -> Result<(), FormatError> {
    for (idx, analysis_uid) in ctx.doc_index.analysis_sheet_ids.iter().enumerate() {
        let sheet_val = match load_analysis_json(zip_index, ctx.id_index, analysis_uid, "sheet.json", ctx.warnings)? {
            Some(v) => v,
            None => continue,
        };
        let Some(sheet_obj) = sheet_val.as_object() else {
            continue;
        };

        let attr = ctx.doc_index.sheet_attrs.get(analysis_uid);
        let is_frozen = attr.is_some_and(|a| a.is_frozen) || sheet_obj.get("isFrozen").and_then(serde_json::Value::as_bool).unwrap_or(false);
        let (sheet_markup, sheet_plain) = sheet_obj.get("title").map(parse_rich_text_value).unwrap_or_default();
        let raw_title = resolve_sheet_title(attr.and_then(|a| a.title.as_deref()), Some(&sheet_markup), Some(&sheet_plain))
            .unwrap_or_else(|| format!("Analysis {}", idx + 1));
        let analysis_class = sheet_obj.get("analysisClass").and_then(serde_json::Value::as_str).unwrap_or("UNKNOWN").trim();
        let color_tag = attr
            .and_then(|a| a.highlight_color)
            .or_else(|| sheet_obj.get("highlightColor").and_then(serde_json::Value::as_str).and_then(parse_archive_color));

        let source_sheet_id = resolve_primary_input_sheet(sheet_obj, analysis_uid, ctx.data_uid_to_sheet_id, ctx.uid_to_sheet_id);
        let params_val = load_analysis_json(zip_index, ctx.id_index, analysis_uid, "parameters.json", ctx.warnings)?;
        let mut translation = params_val.as_ref().and_then(|p| translate_analysis_parameters(analysis_class, p));
        let selection =
            resolve_selected_data_sets(sheet_obj, primary_input_data_sheet_uid(sheet_obj, ctx.data_uid_to_sheet_id), ctx.data_set_positions);
        let selected_data_sets = match selection {
            Ok(sel) => sel,
            Err(reason) => {
                if let Some(tr) = translation.as_mut() {
                    tr.blocking_options.push(reason);
                }
                Vec::new()
            }
        };
        if let Some(tr) = translation.as_mut()
            && let Err(reason) = check_control_in_selection(&tr.kind, &selected_data_sets)
        {
            tr.blocking_options.push(reason);
        }
        if let Some(tr) = translation.as_mut()
            && let Some(ref params) = params_val
            && let Some(ref src_id) = source_sheet_id
            && let Some(src_ds) = doc.data_sheet(src_id)
            && let Err(reason) = check_source_sheet_option_compatibility(analysis_class, params, src_ds)
        {
            tr.blocking_options.push(reason);
        }

        let sid = ctx.warnings.with_scratch(|buf| allocate_valid_unique_sheet_id(Some(analysis_uid), "result", idx + 1, ctx.used_ids, buf));
        let clamped_title = ctx.warnings.with_scratch(|buf| clamp_title(&raw_title, sid.as_str(), buf));

        let mut can_run_live = !is_frozen
            && translation.as_ref().is_some_and(|tr| tr.verification == AnalysisVerificationStatus::CorpusVerified && tr.blocking_options.is_empty())
            && source_sheet_id.as_ref().is_some_and(|src_id| {
                doc.data_sheet(src_id).is_some_and(|ds| translation.as_ref().is_some_and(|tr| tr.kind.is_compatible_with(ds.archetype.kind())))
            });

        // CB-1764: If the live translation omits post-tests (`MultiplicityMethod::None`) but cached
        // `results.json` contains stored pairwise comparisons, keep the analysis as a read-only
        // snapshot rather than silently dropping the stored comparisons.
        let mut cached_results_val: Option<serde_json::Value> = None;
        if can_run_live
            && let Some(tr) = translation.as_mut()
            && analysis_kind_has_no_posttests(&tr.kind)
        {
            cached_results_val = load_analysis_json(zip_index, ctx.id_index, analysis_uid, "results.json", ctx.warnings)?;
            if cached_results_val
                .as_ref()
                .is_some_and(|rv| !extract_cached_analysis_reference_with_params(analysis_class, params_val.as_ref(), rv).pairwise.is_empty())
            {
                tr.blocking_options.push(String::from("stored pairwise comparisons have no translated live post-test counterpart"));
                can_run_live = false;
            }
        }

        let mut result_sheet = if can_run_live
            && let Some(ref tr) = translation
            && let Some(ref src_id) = source_sheet_id
        {
            let (rs, promoted) = build_promoted_live_analysis(
                zip_index,
                ctx.id_index,
                LivePromotionRequest {
                    sid: &sid,
                    src_id,
                    analysis_uid,
                    analysis_class,
                    clamped_title: &clamped_title,
                    kind: &tr.kind,
                    confidence_level: tr.confidence_level,
                    params_val: params_val.as_ref(),
                    selected_data_sets,
                    sheet_obj,
                },
                ctx.warnings,
            )?;
            ctx.promoted_analyses.push(promoted);
            rs
        } else {
            let reason =
                if is_frozen { String::from("frozen in the source file") } else { build_snapshot_reason(analysis_class, translation.as_ref()) };
            let clamped_kind = ctx
                .warnings
                .with_scratch(|buf| clamp_title(if analysis_class.is_empty() { "External analysis" } else { analysis_class }, sid.as_str(), buf));
            let clamped_reason = ctx.warnings.with_scratch(|buf| clamp_title(&reason, sid.as_str(), buf));
            let mut spec = AnalysisSpec::new_imported_snapshot(sid.clone(), source_sheet_id, clamped_kind.clone())?;
            if clamped_title != clamped_kind {
                spec.set_custom_title(Some(clamped_title.clone()))?;
            }
            // Strip leading extension dot so canonical provenance matches `imported:<format_id>`.
            let canonical_format = ".prism".trim_start_matches('.');
            let mut rs = ResultSheet::new_imported(spec, canonical_format, clamped_kind, clamped_reason)?;
            rs.frozen = is_frozen;
            rs.tabs = import_result_tabs_3hop(zip_index, ctx.id_index, analysis_uid, sheet_obj, ctx.warnings)?.into();
            let results_opt = match cached_results_val {
                Some(v) => Some(v),
                None => load_analysis_json(zip_index, ctx.id_index, analysis_uid, "results.json", ctx.warnings)?,
            };
            if let Some(results_val) = results_opt {
                rs.scalars = extract_cached_scalars(&results_val);
            }
            ctx.warnings.push_with(|| {
                ImportWarning::new(
                    ImportWarningKind::UnsupportedAnalysis,
                    format!("analyses/{analysis_uid}"),
                    format!("analysis `{clamped_title}` (`{analysis_class}`) imported as read-only snapshot: {reason}"),
                )
            });
            rs
        };

        result_sheet.color_tag = color_tag;
        result_sheet.floating_notes = import_analysis_floating_notes(zip_index, ctx.id_index, analysis_uid, sheet_obj, ctx.warnings)?;
        ctx.uid_to_sheet_id.insert(analysis_uid.clone(), result_sheet.id.clone());
        doc.add_result_sheet(result_sheet)?;
    }
    Ok(())
}

fn analysis_kind_has_no_posttests(kind: &AnalysisKind) -> bool {
    use curvebook_doc::MultiplicityMethod;
    match kind {
        AnalysisKind::OneWayAnova(spec) => spec.multiplicity.method == MultiplicityMethod::None,
        AnalysisKind::FactorialAnova(spec) => spec.multiplicity.method == MultiplicityMethod::None,
        _ => false,
    }
}

fn build_snapshot_reason(analysis_class: &str, translation: Option<&TranslatedAnalysis>) -> String {
    match translation {
        Some(tr) if !tr.blocking_options.is_empty() => {
            format!("untranslated options for `{analysis_class}`: {}", tr.blocking_options.join("; "))
        }
        Some(tr) if tr.verification == AnalysisVerificationStatus::CorpusVerified => {
            format!("input data sheet for `{analysis_class}` is missing or incompatible for live recompute; preserved cached result")
        }
        Some(_) => {
            format!("mapping for `{analysis_class}` is unverified against corpus recomputation; preserved cached result")
        }
        None => format!("analysis class `{analysis_class}` has no live CurveBook mapping; preserved cached result"),
    }
}

/// External data-set UID → (owning data-sheet UID, zero-based position in that sheet's
/// `table.dataSets` list). The position equals the imported CurveBook data-set index because the
/// importer appends Y data sets in `table.dataSets` order.
pub type ExternalDataSetPositions = BTreeMap<String, (String, usize)>;

/// UID of the first `inputSheets` entry that names an imported data sheet.
#[must_use]
pub fn primary_input_data_sheet_uid<'a>(sheet_obj: &'a JsonMap, data_uid_to_sheet_id: &BTreeMap<String, SheetId>) -> Option<&'a str> {
    sheet_obj.get("inputSheets")?.as_array()?.iter().find_map(|item| {
        let uid = item.as_str().or_else(|| item.get("uid").and_then(serde_json::Value::as_str))?;
        data_uid_to_sheet_id.contains_key(uid).then_some(uid)
    })
}

/// Resolve the analysed data-set subset of an external analysis `sheet.json` into CurveBook
/// [`AnalysisSpec::selected_data_sets`] indices, preserving the listed order.
///
/// Returns an empty selection (analyse every data set) unless `isAllDataAnalyzed` is `false`.
/// Otherwise every `inputDataSets[].uid` must resolve to a Y data set of `source_sheet_uid`;
/// any unresolved, foreign-sheet, or duplicate entry yields `Err` with a blocking reason, so the
/// analysis stays a read-only snapshot rather than silently running on different columns.
pub fn resolve_selected_data_sets(
    sheet_obj: &JsonMap,
    source_sheet_uid: Option<&str>,
    positions: &ExternalDataSetPositions,
) -> Result<Vec<usize>, String> {
    if sheet_obj.get("isAllDataAnalyzed").and_then(serde_json::Value::as_bool) != Some(false) {
        return Ok(Vec::new());
    }
    let Some(source_uid) = source_sheet_uid else {
        return Err(String::from("unresolved input data sheet for selected data sets"));
    };
    let Some(items) = sheet_obj.get("inputDataSets").and_then(serde_json::Value::as_array).filter(|a| !a.is_empty()) else {
        return Err(String::from("`isAllDataAnalyzed` is false but `inputDataSets` is empty"));
    };
    let mut selected = Vec::with_capacity(items.len());
    for item in items {
        let uid = item.as_str().or_else(|| item.get("uid").and_then(serde_json::Value::as_str));
        let Some((owner, pos)) = uid.and_then(|u| positions.get(u)) else {
            return Err(String::from("unresolved input data set"));
        };
        if owner != source_uid {
            return Err(String::from("input data set belongs to another data sheet"));
        }
        if selected.contains(pos) {
            return Err(String::from("duplicate input data set"));
        }
        selected.push(*pos);
    }
    Ok(selected)
}

fn resolve_primary_input_sheet(
    sheet_obj: &JsonMap,
    analysis_uid: &str,
    data_uid_to_sheet_id: &BTreeMap<String, SheetId>,
    uid_to_sheet_id: &BTreeMap<String, SheetId>,
) -> Option<SheetId> {
    let inputs = sheet_obj.get("inputSheets")?.as_array()?;
    for item in inputs {
        let uid = item.as_str().or_else(|| item.get("uid").and_then(serde_json::Value::as_str));
        if let Some(u) = uid
            && let Some(mapped) = data_uid_to_sheet_id.get(u)
        {
            return Some(mapped.clone());
        }
    }
    for item in inputs {
        let uid = item.as_str().or_else(|| item.get("uid").and_then(serde_json::Value::as_str));
        if let Some(u) = uid
            && u != analysis_uid
            && let Some(mapped) = uid_to_sheet_id.get(u)
        {
            return Some(mapped.clone());
        }
    }
    None
}

fn load_analysis_json(
    zip_index: &mut ZipIndex<'_>,
    id_index: &ArchiveIdIndex,
    analysis_uid: &str,
    filename: &str,
    warnings: &mut BoundedImportWarnings,
) -> Result<Option<serde_json::Value>, FormatError> {
    let path = match id_index.find_analysis_entry(analysis_uid, filename) {
        IdLookup::Found(p) => p,
        IdLookup::Missing => {
            if filename == "sheet.json" {
                warnings.push_with(|| {
                    ImportWarning::new(
                        ImportWarningKind::MissingMetadata,
                        format!("analyses/{analysis_uid}"),
                        format!("missing analysis `{filename}` for `{analysis_uid}`; skipping analysis"),
                    )
                });
            }
            return Ok(None);
        }
        IdLookup::Ambiguous(candidates) => {
            warnings.push_with(|| {
                ImportWarning::new(
                    ImportWarningKind::MissingMetadata,
                    format!("analyses/{analysis_uid}"),
                    format!("ambiguous `{filename}` paths for `{analysis_uid}` ({} candidates); skipping", candidates.len()),
                )
            });
            return Ok(None);
        }
    };
    let Some(bytes) = zip_index.read_entry(&path)? else {
        return Ok(None);
    };
    match parse_bounded_json_outcome(&bytes) {
        BoundedJsonOutcome::Value(v) => Ok(Some(v)),
        BoundedJsonOutcome::BudgetExceeded(err) => Err(err),
        BoundedJsonOutcome::SyntaxOrType(err) => {
            warnings.push_with(|| {
                ImportWarning::new(
                    ImportWarningKind::MissingMetadata,
                    path,
                    format!("could not parse analysis `{filename}` for `{analysis_uid}`: {err}"),
                )
            });
            Ok(None)
        }
    }
}

/// Follow the exact 3-hop chain:
/// 1. `analyses/<aUid>/sheet.json` -> `preferredResultSheet` (first) and `resultSheets[].uid`
/// 2. `analyses/<aUid>/result_sheets/<rsUid>.json` -> `name`, `dataSheet` (`<viewUid>`)
/// 3. `data/sheets/<viewUid>/sheet.json` -> `table.uid` -> `data/tables/<tableUid>/data.csv`
fn import_result_tabs_3hop(
    zip_index: &mut ZipIndex<'_>,
    id_index: &ArchiveIdIndex,
    analysis_uid: &str,
    sheet_obj: &JsonMap,
    warnings: &mut BoundedImportWarnings,
) -> Result<Vec<ResultTab>, FormatError> {
    let mut ordered_rs: Vec<(String, Option<String>)> = Vec::new();
    let mut seen_rs = HashSet::new();

    if let Some(pref) = sheet_obj.get("preferredResultSheet").and_then(serde_json::Value::as_str).filter(|s| !s.trim().is_empty())
        && seen_rs.insert(pref.to_owned())
    {
        ordered_rs.push((pref.to_owned(), None));
    }
    if let Some(arr) = sheet_obj.get("resultSheets").and_then(serde_json::Value::as_array) {
        for item in arr {
            let uid = item.as_str().or_else(|| item.get("uid").and_then(serde_json::Value::as_str));
            let title = item.get("title").map(|v| parse_rich_text_value(v).1).filter(|s| !s.trim().is_empty());
            if let Some(u) = uid.filter(|s| !s.trim().is_empty()) {
                if seen_rs.insert(u.to_owned()) {
                    ordered_rs.push((u.to_owned(), title));
                } else if let Some(existing) = ordered_rs.iter_mut().find(|(id, _)| id == u)
                    && existing.1.is_none()
                {
                    existing.1 = title;
                }
            }
        }
    }

    let total_tabs = ordered_rs.len();
    if total_tabs > MAX_TABS_PER_ANALYSIS {
        warnings.push_with(|| {
            ImportWarning::new(
                ImportWarningKind::TruncatedMetadata,
                format!("analyses/{analysis_uid}"),
                format!("analysis `{analysis_uid}` has {total_tabs} result tabs; imported first {MAX_TABS_PER_ANALYSIS} of {total_tabs} tabs"),
            )
        });
    }
    let mut tabs = Vec::new();
    for (tab_idx, (rs_uid, fallback_title)) in ordered_rs.into_iter().take(MAX_TABS_PER_ANALYSIS).enumerate() {
        let Some(tab) = load_single_result_tab(zip_index, id_index, analysis_uid, &rs_uid, fallback_title.as_deref(), tab_idx, warnings)? else {
            continue;
        };
        tabs.push(tab);
    }
    Ok(tabs)
}

pub(super) struct ResolvedViewTable {
    pub(super) rs_obj: JsonMap,
    pub(super) view_sheet: ExternalDataSheetJson,
    pub(super) records: Vec<Vec<String>>,
}

pub(super) fn load_three_hop_view_table(
    zip_index: &mut ZipIndex<'_>,
    id_index: &ArchiveIdIndex,
    analysis_uid: &str,
    rs_uid: &str,
    warnings: Option<&mut BoundedImportWarnings>,
) -> Result<Option<ResolvedViewTable>, FormatError> {
    let rs_loc = format!("analyses/{analysis_uid}/result_sheets/{rs_uid}");
    let rs_path = match id_index.find_analysis_result_sheet_json(analysis_uid, rs_uid) {
        IdLookup::Found(p) => p,
        IdLookup::Missing => {
            if let Some(w) = warnings {
                w.push_with(|| {
                    ImportWarning::new(
                        ImportWarningKind::MissingMetadata,
                        rs_loc.clone(),
                        format!("missing result sheet JSON for `{rs_uid}`; skipping tab"),
                    )
                });
            }
            return Ok(None);
        }
        IdLookup::Ambiguous(candidates) => {
            if let Some(w) = warnings {
                w.push_with(|| {
                    ImportWarning::new(
                        ImportWarningKind::MissingMetadata,
                        rs_loc.clone(),
                        format!("ambiguous result sheet `{rs_uid}` ({} candidates); skipping tab", candidates.len()),
                    )
                });
            }
            return Ok(None);
        }
    };
    let Some(rs_bytes) = zip_index.read_entry(&rs_path)? else {
        if let Some(w) = warnings {
            w.push_with(|| {
                ImportWarning::new(
                    ImportWarningKind::MissingMetadata,
                    rs_path.clone(),
                    format!("could not read result sheet JSON `{rs_path}` for `{rs_uid}`; skipping tab"),
                )
            });
        }
        return Ok(None);
    };
    let rs_val = match parse_bounded_json_outcome(&rs_bytes) {
        BoundedJsonOutcome::Value(v) => v,
        BoundedJsonOutcome::BudgetExceeded(err) => return Err(err),
        BoundedJsonOutcome::SyntaxOrType(err) => {
            if let Some(w) = warnings {
                w.push_with(|| {
                    ImportWarning::new(
                        ImportWarningKind::UnsupportedChunk,
                        rs_path.clone(),
                        format!("malformed result sheet JSON for `{rs_uid}`: {err}; skipping tab"),
                    )
                });
            }
            return Ok(None);
        }
    };
    let Some(rs_obj) = rs_val.as_object().cloned() else {
        if let Some(w) = warnings {
            w.push_with(|| {
                ImportWarning::new(
                    ImportWarningKind::UnsupportedChunk,
                    rs_path.clone(),
                    format!("result sheet JSON for `{rs_uid}` is not an object; skipping tab"),
                )
            });
        }
        return Ok(None);
    };
    let Some(view_uid) = rs_obj.get("dataSheet").and_then(serde_json::Value::as_str).filter(|s| !s.trim().is_empty()) else {
        if let Some(w) = warnings {
            w.push_with(|| {
                ImportWarning::new(
                    ImportWarningKind::MissingMetadata,
                    rs_path.clone(),
                    format!("result sheet `{rs_uid}` is missing a `dataSheet` reference; skipping tab"),
                )
            });
        }
        return Ok(None);
    };

    let view_sheet_path = match id_index.find_data_sheet_json(view_uid) {
        IdLookup::Found(p) => p,
        IdLookup::Missing => {
            if let Some(w) = warnings {
                w.push_with(|| {
                    ImportWarning::new(
                        ImportWarningKind::MissingMetadata,
                        rs_loc.clone(),
                        format!("missing view sheet JSON `{view_uid}` referenced by result sheet `{rs_uid}`; skipping tab"),
                    )
                });
            }
            return Ok(None);
        }
        IdLookup::Ambiguous(candidates) => {
            if let Some(w) = warnings {
                w.push_with(|| {
                    ImportWarning::new(
                        ImportWarningKind::MissingMetadata,
                        rs_loc.clone(),
                        format!("ambiguous view sheet JSON `{view_uid}` ({} candidates) for result sheet `{rs_uid}`; skipping tab", candidates.len()),
                    )
                });
            }
            return Ok(None);
        }
    };
    let Some(view_bytes) = zip_index.read_entry(&view_sheet_path)? else {
        if let Some(w) = warnings {
            w.push_with(|| {
                ImportWarning::new(
                    ImportWarningKind::MissingMetadata,
                    view_sheet_path.clone(),
                    format!("could not read view sheet JSON `{view_sheet_path}` for result sheet `{rs_uid}`; skipping tab"),
                )
            });
        }
        return Ok(None);
    };
    let view_val = match parse_bounded_json_outcome(&view_bytes) {
        BoundedJsonOutcome::Value(v) => v,
        BoundedJsonOutcome::BudgetExceeded(err) => return Err(err),
        BoundedJsonOutcome::SyntaxOrType(err) => {
            if let Some(w) = warnings {
                w.push_with(|| {
                    ImportWarning::new(
                        ImportWarningKind::UnsupportedChunk,
                        view_sheet_path.clone(),
                        format!("malformed view sheet JSON `{view_uid}` for result sheet `{rs_uid}`: {err}; skipping tab"),
                    )
                });
            }
            return Ok(None);
        }
    };
    let Some(view_sheet) = ExternalDataSheetJson::from_json(&view_val) else {
        if let Some(w) = warnings {
            w.push_with(|| {
                ImportWarning::new(
                    ImportWarningKind::UnsupportedChunk,
                    view_sheet_path.clone(),
                    format!("unsupported view sheet schema `{view_uid}` for result sheet `{rs_uid}`; skipping tab"),
                )
            });
        }
        return Ok(None);
    };
    let Some(table_uid) = view_sheet.table.uid.as_deref() else {
        if let Some(w) = warnings {
            w.push_with(|| {
                ImportWarning::new(
                    ImportWarningKind::MissingMetadata,
                    view_sheet_path.clone(),
                    format!("view sheet `{view_uid}` for result sheet `{rs_uid}` is missing `table.uid`; skipping tab"),
                )
            });
        }
        return Ok(None);
    };
    let csv_path = match id_index.find_table_csv(table_uid) {
        IdLookup::Found(p) => p,
        IdLookup::Missing => {
            if let Some(w) = warnings {
                w.push_with(|| {
                    ImportWarning::new(
                        ImportWarningKind::MissingMetadata,
                        rs_loc.clone(),
                        format!("missing cached result CSV for table `{table_uid}` (result sheet `{rs_uid}`); skipping tab"),
                    )
                });
            }
            return Ok(None);
        }
        IdLookup::Ambiguous(candidates) => {
            if let Some(w) = warnings {
                w.push_with(|| {
                    ImportWarning::new(
                        ImportWarningKind::MissingMetadata,
                        rs_loc.clone(),
                        format!(
                            "ambiguous cached result CSV for table `{table_uid}` ({} candidates, result sheet `{rs_uid}`); skipping tab",
                            candidates.len()
                        ),
                    )
                });
            }
            return Ok(None);
        }
    };
    let Some(csv_bytes) = zip_index.read_entry(&csv_path)? else {
        if let Some(w) = warnings {
            w.push_with(|| {
                ImportWarning::new(
                    ImportWarningKind::MissingMetadata,
                    csv_path.clone(),
                    format!("could not read cached result CSV `{csv_path}` for result sheet `{rs_uid}`; skipping tab"),
                )
            });
        }
        return Ok(None);
    };
    let Ok(csv_text) = std::str::from_utf8(&csv_bytes) else {
        if let Some(w) = warnings {
            w.push_with(|| {
                ImportWarning::new(
                    ImportWarningKind::UnsupportedChunk,
                    csv_path.clone(),
                    format!("cached result CSV `{csv_path}` for result sheet `{rs_uid}` is not valid UTF-8; skipping tab"),
                )
            });
        }
        return Ok(None);
    };
    let opts = CsvOptions { header_rows: 0, parse_asterisk_exclusions: false, ..CsvOptions::csv() };
    let records = match parse_delimited_records(csv_text, &opts) {
        Ok(records) => records,
        Err(err) => {
            if let Some(w) = warnings {
                w.push_with(|| {
                    ImportWarning::new(
                        ImportWarningKind::UnsupportedChunk,
                        csv_path.clone(),
                        format!("could not parse cached result CSV `{csv_path}` for result sheet `{rs_uid}`: {err}; skipping tab"),
                    )
                });
            }
            return Ok(None);
        }
    };
    Ok(Some(ResolvedViewTable { rs_obj, view_sheet, records }))
}

fn load_single_result_tab(
    zip_index: &mut ZipIndex<'_>,
    id_index: &ArchiveIdIndex,
    analysis_uid: &str,
    rs_uid: &str,
    fallback_title: Option<&str>,
    tab_idx: usize,
    warnings: &mut BoundedImportWarnings,
) -> Result<Option<ResultTab>, FormatError> {
    let Some(ResolvedViewTable { rs_obj, view_sheet, records }) =
        load_three_hop_view_table(zip_index, id_index, analysis_uid, rs_uid, Some(warnings))?
    else {
        return Ok(None);
    };
    let tab_title = rs_obj
        .get("name")
        .map(|v| parse_rich_text_value(v).1)
        .filter(|s| !s.trim().is_empty())
        .or_else(|| fallback_title.map(str::to_owned))
        .unwrap_or_else(|| format!("Tab {}", tab_idx + 1));

    let has_row_titles = view_sheet.table.row_titles_data_set.is_some();
    let ResolvedViewColumns { mut headers, series_x, total_declared_cols } = resolve_view_column_headers(zip_index, id_index, &view_sheet)?;
    let max_csv_cols = records.iter().map(Vec::len).max().unwrap_or(0);
    let data_col_start = usize::from(has_row_titles);
    let series_col_offset = usize::from(series_x.is_some());
    let inferred_data_cols = max_csv_cols.saturating_sub(data_col_start).saturating_add(series_col_offset);
    let raw_col_count = total_declared_cols.max(headers.len()).max(inferred_data_cols);
    let col_count = raw_col_count.clamp_or_lo(1, MAX_RESULT_TAB_COLS);
    while headers.len() < col_count {
        headers.push(default_column_label(headers.len()));
    }
    headers.truncate(col_count);

    let total_rows = records.len();
    let mut row_labels = Vec::new();
    let mut rows = Vec::new();
    for (r_idx, rec) in records.iter().take(MAX_RESULT_TAB_ROWS).enumerate() {
        let label = if has_row_titles { rec.first().map(|s| s.trim().to_owned()).unwrap_or_default() } else { String::new() };
        let mut cells = Vec::with_capacity(col_count);
        if let Some((start, step)) = series_x {
            let x_val = start + (r_idx as f64) * step;
            cells.push(if x_val.is_finite() { ResultCell::Number { value: x_val, prefix: None, units: None } } else { ResultCell::Empty });
        }
        let csv_cols_to_read = col_count.saturating_sub(series_col_offset);
        for c in 0..csv_cols_to_read {
            let token = rec.get(data_col_start + c).map(String::as_str).unwrap_or("").trim();
            cells.push(parse_result_cell_token(token));
        }
        row_labels.push(label);
        rows.push(cells);
    }

    let tab_id = format!("imported-tab-{}", tab_idx + 1);
    let clamped_title = warnings.with_scratch(|buf| clamp_title(&tab_title, &tab_id, buf));
    let mut footnotes = vec![String::from("Imported read-only cached result table from external `.prism` archive.")];
    if total_rows > MAX_RESULT_TAB_ROWS {
        let note = format!("Showing first {MAX_RESULT_TAB_ROWS} of {total_rows} rows (truncated at import limit).");
        footnotes.push(note.clone());
        warnings.push_with(|| {
            ImportWarning::new(
                ImportWarningKind::TruncatedMetadata,
                format!("analyses/{analysis_uid}/result_sheets/{rs_uid}"),
                format!("result tab `{clamped_title}`: {note}"),
            )
        });
    }
    if raw_col_count > MAX_RESULT_TAB_COLS {
        let note = format!("Showing first {MAX_RESULT_TAB_COLS} of {raw_col_count} columns (truncated at import limit).");
        footnotes.push(note.clone());
        warnings.push_with(|| {
            ImportWarning::new(
                ImportWarningKind::TruncatedMetadata,
                format!("analyses/{analysis_uid}/result_sheets/{rs_uid}"),
                format!("result tab `{clamped_title}`: {note}"),
            )
        });
    }
    Ok(Some(ResultTab {
        id: tab_id,
        title: clamped_title,
        kind: if tab_idx == 0 { ResultTabKind::MainSummary } else { ResultTabKind::Diagnostics },
        column_headers: headers,
        row_labels,
        rows,
        footnotes,
    }))
}

pub(super) fn read_dataset_meta(
    zip_index: &mut ZipIndex<'_>,
    id_index: &ArchiveIdIndex,
    uid: &str,
) -> Result<Option<ExternalDataSetJson>, FormatError> {
    let IdLookup::Found(path) = id_index.find_dataset_json(uid) else {
        return Ok(None);
    };
    let Some(bytes) = zip_index.read_entry(&path)? else {
        return Ok(None);
    };
    match parse_bounded_json_outcome(&bytes) {
        BoundedJsonOutcome::Value(val) => Ok(ExternalDataSetJson::from_json(&val)),
        BoundedJsonOutcome::BudgetExceeded(err) => Err(err),
        BoundedJsonOutcome::SyntaxOrType(_) => Ok(None),
    }
}

pub(super) fn resolve_view_x_width(table_x_format: Option<&str>, x_meta: Option<&ExternalDataSetJson>) -> usize {
    let x_fmt = table_x_format.or_else(|| x_meta.and_then(|ds| ds.format.as_deref()));
    match x_fmt.map(str::to_ascii_lowercase).as_deref() {
        Some("series") => 0,
        Some("y_errorbar" | "date_se") => 2,
        _ => 1,
    }
}

pub(super) fn resolve_data_format_width(data_format: Option<&str>, replicates_count: Option<usize>) -> usize {
    let fallback_rep = replicates_count.unwrap_or(1).clamp_or_lo(1, MAX_RESULT_TAB_COLS);
    match data_format.map(str::to_ascii_lowercase).as_deref() {
        Some("y_replicates" | "text_replicates") | None => fallback_rep,
        Some("y_sd_n" | "y_se_n" | "y_plus_minus" | "y_high_low" | "y_cv_n") => 3,
        Some("y_sd" | "y_se") => 2,
        _ => 1,
    }
}

struct ResolvedViewColumns {
    headers: Vec<String>,
    series_x: Option<(f64, f64)>,
    total_declared_cols: usize,
}

fn resolve_view_column_headers(
    zip_index: &mut ZipIndex<'_>,
    id_index: &ArchiveIdIndex,
    view_sheet: &ExternalDataSheetJson,
) -> Result<ResolvedViewColumns, FormatError> {
    let mut headers = Vec::new();
    let mut series_x: Option<(f64, f64)> = None;
    let mut total_cols = 0_usize;
    if let Some(x_uid) = view_sheet.table.x_data_set.as_deref() {
        let x_meta = read_dataset_meta(zip_index, id_index, x_uid)?;
        let x_width = resolve_view_x_width(view_sheet.table.x_data_set_format.as_deref(), x_meta.as_ref());
        if x_width == 0
            && let Some(ref ds) = x_meta
            && let Some(rep) = ds.replicates.first()
            && let (Some(start), Some(step)) = (rep.start_value, rep.interval)
        {
            series_x = Some((start, step));
            total_cols = total_cols.saturating_add(1);
            headers.push(ds.title_plain.clone().unwrap_or_else(|| String::from("X")));
        } else if x_width > 0 {
            total_cols = total_cols.saturating_add(x_width);
            let x_title = x_meta.and_then(|ds| ds.title_plain).unwrap_or_else(|| String::from("X"));
            headers.push(x_title.clone());
            if x_width == 2 && headers.len() < MAX_RESULT_TAB_COLS {
                headers.push(format!("{x_title} (±)"));
            }
        }
    }
    let data_fmt_width = resolve_data_format_width(view_sheet.table.data_format.as_deref(), view_sheet.table.replicates_count);
    for (idx, ds_uid) in view_sheet.table.data_sets.iter().enumerate() {
        let ds_meta = read_dataset_meta(zip_index, id_index, ds_uid)?;
        let width = ds_meta.as_ref().map(|ds| ds.replicates.len()).filter(|&n| n > 0).unwrap_or(data_fmt_width).max(1);
        total_cols = total_cols.saturating_add(width);
        if headers.len() >= MAX_RESULT_TAB_COLS {
            continue;
        }
        let capped_w = width.min(MAX_RESULT_TAB_COLS);
        let title = ds_meta.and_then(|ds| ds.title_plain).unwrap_or_else(|| default_column_label(idx));
        if capped_w <= 1 {
            headers.push(title);
        } else {
            for s in 0..capped_w {
                if headers.len() >= MAX_RESULT_TAB_COLS {
                    break;
                }
                headers.push(format!("{title} ({})", s + 1));
            }
        }
    }
    Ok(ResolvedViewColumns { headers, series_x, total_declared_cols: total_cols })
}

fn parse_result_cell_token(token: &str) -> ResultCell {
    if token.is_empty() {
        return ResultCell::Empty;
    }
    if let Ok(v) = token.parse::<f64>()
        && v.is_finite()
        && !crate::schema_richtext::is_nonzero_underflow_token(token, v)
    {
        return ResultCell::Number { value: v, prefix: None, units: None };
    }
    ResultCell::Text(token.to_owned())
}
