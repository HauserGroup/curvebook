//! External `.prism` analysis translation, 3-hop `preferredResultSheet` imported-result ingestion,
//! data-driven mapping table with textbook justifications, and cached-vs-recomputed diagnostics (§5.2).

mod crosswalk;
mod import;
mod registry;
mod transform_cache;
mod translate;

pub use crosswalk::{
    CACHED_PAIRWISE_LINKS, CACHED_SCALAR_LINKS, CachedAnalysisReference, CachedBound, CachedPairwiseLink, CachedPairwiseRef, CachedResultDiagnostic,
    CachedScalarDiff, CachedScalarLink, CachedScalarRef, CrosswalkComparison, ImportedAnalysisFallback, PromotedAnalysisRef, TranslatedAnalysis,
    cached_values_for_link, compare_recomputed_against_cached_results, compare_recomputed_against_reference, extract_cached_analysis_reference,
    extract_cached_analysis_reference_with_params,
};
pub(crate) use import::{AnalysisImportContext, import_external_analyses};
pub use import::{ExternalDataSetPositions, primary_input_data_sheet_uid, resolve_selected_data_sets};
pub use registry::{
    ANALYSIS_MAPPINGS, AnalysisDesignKey, AnalysisMappingRow, AnalysisVerificationStatus, CorpusDesignEvidence, DesignTail,
    MIN_VERIFIED_DESIGN_AGREEMENT_DEN, MIN_VERIFIED_DESIGN_AGREEMENT_NUM, MIN_VERIFIED_DESIGN_ANALYSES, MIN_VERIFIED_DESIGN_SOURCES,
    VERIFIED_ANALYSIS_DESIGNS, VerifiedAnalysisDesign, extract_analysis_design_key, find_analysis_mapping, find_verified_analysis_design,
};
pub use transform_cache::{
    CachedTransformTable, compare_recomputed_transform_against_cached_table, count_analyzable_finite_cells, load_cached_transform_table,
};
pub use translate::{check_control_in_selection, translate_analysis_parameters};

fn source_sheet_max_y_subcolumns(source_ds: &curvebook_doc::DataSheet) -> usize {
    match &source_ds.archetype {
        curvebook_doc::TableArchetype::Xy(t) => t.y_subcolumn_mode.subcolumn_count(),
        curvebook_doc::TableArchetype::Column(t) => t.subcolumn_mode.subcolumn_count(),
        curvebook_doc::TableArchetype::Grouped(t) => t.subcolumn_mode.subcolumn_count(),
        curvebook_doc::TableArchetype::Nested(t) => t.groups.iter().map(|g| g.subcolumn_titles.len()).max().unwrap_or(1),
        curvebook_doc::TableArchetype::Contingency(_)
        | curvebook_doc::TableArchetype::Survival(_)
        | curvebook_doc::TableArchetype::PartsOfWhole(_)
        | curvebook_doc::TableArchetype::MultipleVariables(_) => 1,
    }
}

/// Validate analysis options whose translation depends on the resolved source [`DataSheet`](curvebook_doc::DataSheet)
/// layout (for example, replicate aggregation modes on multi-subcolumn tables).
pub fn check_source_sheet_option_compatibility(
    foreign_class: &str,
    params_json: &serde_json::Value,
    source_ds: &curvebook_doc::DataSheet,
) -> Result<(), String> {
    if foreign_class.trim().eq_ignore_ascii_case("IDENTIFY_OUTLIERS") {
        let content = params_json.get("content").and_then(serde_json::Value::as_object).or_else(|| params_json.as_object());
        let handle_reps = content
            .and_then(|c| c.get("data"))
            .and_then(serde_json::Value::as_object)
            .and_then(|d| d.get("handleReplicatesAs"))
            .and_then(serde_json::Value::as_str);
        if matches!(handle_reps, None | Some("AVERAGE")) && source_sheet_max_y_subcolumns(source_ds) > 1 {
            return Err(String::from("outlier detection with row-averaged replicates on a multi-subcolumn table is not yet translated"));
        }
    }
    Ok(())
}

/// Maximum number of cached result tabs imported per analysis sheet.
const MAX_TABS_PER_ANALYSIS: usize = 32;
/// Maximum number of rows imported per cached result view tab.
const MAX_RESULT_TAB_ROWS: usize = 10_000;
/// Maximum number of columns imported per cached result view tab.
const MAX_RESULT_TAB_COLS: usize = 256;
/// Maximum number of cached scalar entries extracted from `results.json` per analysis.
const MAX_CACHED_SCALARS_PER_ANALYSIS: usize = 256;

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
mod tests {
    use super::import::{LivePromotionRequest, build_promoted_live_analysis};
    use super::*;
    use crate::schema::ArchiveIdIndex;
    use curvebook_doc::{AnalysisKind, MultiplicityMethod, MultiplicitySpec, OneWayAnovaSpec, OneWayMethod, ResultProvenance, ResultStatus, SheetId};
    use curvebook_format_core::error::BoundedImportWarnings;
    use curvebook_format_core::zip::{ZipIndex, ZipLimits, ZipReadOptions, ZipWriter};
    use serde_json::json;

    #[test]
    fn build_promoted_live_analysis_captures_reference_and_3hop_fallback() {
        let mut writer = ZipWriter::new();
        writer
            .add_file(
                "analyses/an-1/results.json",
                serde_json::to_vec(&json!({
                    "content": {
                        "ordinaryAnovaModel": {
                            "anovaTable": {
                                "colFactor": { "fTest": { "f": 9.5, "pValue": { "state": "P_VALUE_LESS", "value": 1e-15 } } }
                            },
                            "multipleComparisons": {
                                "tests": {
                                    "uA": {
                                        "id": { "col": { "idx": 2 } },
                                        "value": {
                                            "uB": {
                                                "id": { "col": { "idx": 0 } },
                                                "value": {
                                                    "status": "VALID",
                                                    "meansDifference": -6.25,
                                                    "pValueAdjusted": { "state": "P_VALUE_EQUAL", "value": 0.004 }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }))
                .unwrap(),
            )
            .unwrap();
        writer
            .add_file(
                "analyses/an-1/result_sheets/rs-main.json",
                serde_json::to_vec(&json!({"uid": "rs-main", "name": "ANOVA table", "dataSheet": "view-1"})).unwrap(),
            )
            .unwrap();
        writer
            .add_file(
                "data/sheets/view-1/sheet.json",
                serde_json::to_vec(&json!({
                    "uid": "view-1",
                    "flags": ["ANALYSIS_VIEW"],
                    "table": { "uid": "t-view", "format": "view", "dataFormat": "text", "rowTitlesDataSet": "ds-rt", "dataSets": ["ds-val"] }
                }))
                .unwrap(),
            )
            .unwrap();
        writer
            .add_file("data/sets/ds-rt.json", serde_json::to_vec(&json!({"title": "Row", "replicates": [{"valueType": "string"}]})).unwrap())
            .unwrap();
        writer
            .add_file("data/sets/ds-val.json", serde_json::to_vec(&json!({"title": "Value", "replicates": [{"valueType": "string"}]})).unwrap())
            .unwrap();
        writer.add_file("data/tables/t-view/data.csv", b"F,9.5\n".to_vec()).unwrap();
        let bytes = writer.finish().unwrap();

        let mut zip_index = ZipIndex::from_bytes_with_options(&bytes, ZipLimits::default(), ZipReadOptions::external_interop()).unwrap();
        let id_index = ArchiveIdIndex::from_zip_index(&zip_index);
        let sheet_val = json!({
            "uid": "an-1",
            "analysisClass": "ONE_WAY_ANOVA",
            "preferredResultSheet": "rs-main",
            "resultSheets": [{ "uid": "rs-main", "title": "ANOVA table" }]
        });
        let kind = AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::OrdinaryAnova,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::TukeyHsd, ..MultiplicitySpec::default() },
            ..OneWayAnovaSpec::default()
        });
        let mut warnings = BoundedImportWarnings::new();
        let (rs, promoted) = build_promoted_live_analysis(
            &mut zip_index,
            &id_index,
            LivePromotionRequest {
                sid: &SheetId::new("res-an-1"),
                src_id: &SheetId::new("data-1"),
                analysis_uid: "an-1",
                analysis_class: "ONE_WAY_ANOVA",
                clamped_title: "One-way ANOVA",
                kind: &kind,
                confidence_level: None,
                params_val: None,
                selected_data_sets: vec![0, 2],
                sheet_obj: sheet_val.as_object().unwrap(),
            },
            &mut warnings,
        )
        .unwrap();

        assert_eq!(warnings.retained_len(), 0);
        assert_eq!(warnings.suppressed_count(), 0);
        assert_eq!(rs.status, ResultStatus::Dirty);
        assert_eq!(rs.provenance, ResultProvenance::Computed);
        assert_eq!(rs.analysis.selected_data_sets, vec![0, 2]);
        assert_eq!(rs.analysis.custom_title.as_deref(), Some("One-way ANOVA"));
        assert_eq!(promoted.sheet_id, SheetId::new("res-an-1"));
        assert_eq!(promoted.analysis_uid, "an-1");
        assert_eq!(promoted.foreign_class, "ONE_WAY_ANOVA");
        assert!((promoted.abs_tol - 1e-9).abs() < 1e-15);
        assert!((promoted.rel_tol - 1e-6).abs() < 1e-15);
        assert_eq!(promoted.reference.scalars.len(), 2);
        assert!(promoted.reference.scalars.iter().any(|s| s.key == "P value" && s.bound == CachedBound::LessThan));
        assert_eq!(promoted.reference.pairwise.len(), 1);
        assert_eq!(promoted.reference.pairwise[0].col_a, 2);
        assert_eq!(promoted.reference.pairwise[0].col_b, 0);
        assert_eq!(promoted.reference.pairwise[0].p_or_q, Some((0.004, CachedBound::Equal, false)));
        assert_eq!(promoted.reference.pairwise[0].means_diff, Some(-6.25));
        assert_eq!(promoted.reference.pairwise[0].p_abs_tol, Some(1e-5));
        assert_eq!(promoted.fallback.original_kind_label, "ONE_WAY_ANOVA");
        assert_eq!(promoted.fallback.tabs.len(), 1);
        assert_eq!(promoted.fallback.tabs[0].title, "ANOVA table");
        assert!(!promoted.fallback.scalars.is_empty());
    }
}
