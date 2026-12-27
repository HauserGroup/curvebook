//! Upstream DAG normalisation ancestry helpers shared between DAG recalculation and pre-flight audit.

use std::collections::HashSet;

use curvebook_doc::{AnalysisKind, BaselineKind, BaselineOperation, NormalizeAnchor, ProjectDocument, ResultSheet, SheetId, TransformAnalysisSpec};

/// Walk upstream `ResultSheet` transforms from `source_id` and return the first sheet performing
/// control-column normalisation (`Normalize` with `ControlColumnMean` or `RemoveBaseline` ratio /
/// percent-change / fractional-change against control columns).
pub(crate) fn find_upstream_control_normalisation<'a>(doc: &'a ProjectDocument, source_id: &SheetId) -> Option<&'a ResultSheet> {
    let mut visited: HashSet<&SheetId> = HashSet::new();
    let mut cursor = Some(source_id);
    while let Some(sid) = cursor {
        if !visited.insert(sid) {
            break;
        }
        let up = doc.result_sheet(sid)?;
        match &up.analysis.kind {
            AnalysisKind::Transform(TransformAnalysisSpec::Normalize { zero_anchor, hundred_anchor, .. })
                if matches!(zero_anchor, NormalizeAnchor::ControlColumnMean { .. })
                    || matches!(hundred_anchor, NormalizeAnchor::ControlColumnMean { .. }) =>
            {
                return Some(up);
            }
            AnalysisKind::Transform(TransformAnalysisSpec::RemoveBaseline {
                baseline_columns,
                operation: BaselineOperation::Ratio | BaselineOperation::PercentChange | BaselineOperation::FractionalChange,
                baseline_kind,
                ..
            }) => {
                let uses_control_col = match baseline_kind {
                    None => !baseline_columns.is_empty(),
                    Some(BaselineKind::ColumnsRowWise(_) | BaselineKind::ColumnsMean(_) | BaselineKind::PairedEveryOtherColumn) => true,
                    Some(
                        BaselineKind::Constant(_)
                        | BaselineKind::RowRangeMean { .. }
                        | BaselineKind::FirstAndLastLinear { .. }
                        | BaselineKind::OlsLinearWithX { .. },
                    ) => false,
                };
                if uses_control_col {
                    return Some(up);
                }
            }
            _ => {}
        }
        cursor = up.analysis.source_sheet_id.as_ref();
    }
    None
}

/// Walk upstream `ResultSheet` transforms from `source_id` and return the first sheet performing
/// any `[0%, 100%]` normalisation or percent-change baseline scaling.
pub(crate) fn find_upstream_any_normalisation<'a>(doc: &'a ProjectDocument, source_id: &SheetId) -> Option<&'a ResultSheet> {
    let mut visited: HashSet<&SheetId> = HashSet::new();
    let mut cursor = Some(source_id);
    while let Some(sid) = cursor {
        if !visited.insert(sid) {
            break;
        }
        let up = doc.result_sheet(sid)?;
        if matches!(
            &up.analysis.kind,
            AnalysisKind::Transform(
                TransformAnalysisSpec::Normalize { .. } | TransformAnalysisSpec::RemoveBaseline { operation: BaselineOperation::PercentChange, .. }
            )
        ) {
            return Some(up);
        }
        cursor = up.analysis.source_sheet_id.as_ref();
    }
    None
}
