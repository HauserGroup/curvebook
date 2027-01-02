//! Engine command `table.setStudyDesign` and new-analysis default propagation (`R38.7`).

use curvebook_doc::{AnalysisKind, AnalysisSpec, ProjectDocument, StudyDeclaration, StudySourceRef, TableArchetype};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::cmd::Ctx;
use crate::cmd::helpers::{parse_sheet_id, require_unfrozen_data_sheet_mut};
use crate::{CommandOutcome, EngineError};

fn inline_sheet_id_refs(val: &mut serde_json::Value) {
    if let Some(obj) = val.as_object_mut() {
        if obj.get("$ref").and_then(|v| v.as_str()) == Some("#/$defs/SheetId") {
            obj.clear();
            obj.insert(String::from("type"), json!("string"));
            obj.insert(String::from("minLength"), json!(1));
            return;
        }
        for child in obj.values_mut() {
            inline_sheet_id_refs(child);
        }
    } else if let Some(arr) = val.as_array_mut() {
        for item in arr {
            inline_sheet_id_refs(item);
        }
    }
}

fn study_declaration_param_schema(_gen: &mut schemars::SchemaGenerator) -> schemars::Schema {
    let mut inner = serde_json::to_value(curvebook_doc::study_design::study_declaration_schema()).unwrap_or_else(|_| json!({ "type": "object" }));
    inline_sheet_id_refs(&mut inner);
    let val = json!({
        "anyOf": [
            inner,
            { "type": "null" }
        ]
    });
    serde_json::from_value(val).unwrap_or_else(|_| schemars::json_schema!({ "type": ["object", "null"] }))
}

/// Parameters for `table.setStudyDesign` (`R38.7`).
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetStudyDesignParams {
    /// Target data sheet identifier.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Reusable study-role and quantity declaration (`null` clears the declaration).
    #[serde(default)]
    #[schemars(schema_with = "study_declaration_param_schema")]
    pub study_design: Option<StudyDeclaration>,
}

/// Set or clear the optional reusable [`StudyDeclaration`] on a [`DataSheet`](curvebook_doc::DataSheet).
///
/// Changes never rewrite or recalculate existing analyses; compatible defaults are copied into
/// **new** analyses only.
pub(crate) fn exec_set_study_design(ctx: &mut Ctx<'_>, p: SetStudyDesignParams) -> Result<CommandOutcome, EngineError> {
    let sheet_id = parse_sheet_id(&p.sheet_id)?;
    let normalized = p.study_design.filter(|sd| !sd.is_empty());
    if let Some(ref sd) = normalized {
        sd.validate()?;
    }

    let ds = require_unfrozen_data_sheet_mut(&mut ctx.session.doc, &sheet_id)?;
    let col_count = ds.archetype.column_count();
    let conflicts = normalized.as_ref().map_or_else(Vec::new, |sd| sd.conflicts(col_count));
    if ds.study_design == normalized {
        return Ok(CommandOutcome::read_only(
            "table.setStudyDesign",
            format!("study design of `{}` is unchanged", sheet_id.as_str()),
            json!({
                "sheet_id": sheet_id.as_str(),
                "study_design": ds.study_design,
                "conflicts": conflicts,
                "changed": false,
                "recalculated_sheets": 0_usize,
            }),
        ));
    }

    ds.study_design = normalized;
    let payload = json!({
        "sheet_id": sheet_id.as_str(),
        "study_design": ds.study_design,
        "conflicts": conflicts,
        "changed": true,
        "recalculated_sheets": 0_usize,
    });
    Ok(CommandOutcome::mutated("table.setStudyDesign", format!("updated study design on `{}`", sheet_id.as_str()), payload))
}

/// Copy compatible defaults from the source sheet's [`StudyDeclaration`] into a **new** analysis
/// specification only when the caller did not supply an explicit binding.
///
/// Broken or out-of-range bindings are never copied silently.
pub(crate) fn apply_study_design_defaults_for_new_analysis(doc: &ProjectDocument, spec: &mut AnalysisSpec, combined: &serde_json::Value) {
    let Some(ref src_id) = spec.source_sheet_id else {
        return;
    };
    let Some(ds) = doc.data_sheet(src_id) else {
        return;
    };
    let Some(ref sd) = ds.study_design else {
        return;
    };
    let TableArchetype::MultipleVariables(mv) = &ds.archetype else {
        return;
    };
    let col_count = mv.variables.len();
    let has_explicit =
        |key: &str| combined.get(key).is_some_and(|v| !v.is_null()) || combined.get("spec").and_then(|s| s.get(key)).is_some_and(|v| !v.is_null());
    let valid_col = |binding: Option<&StudySourceRef>| match binding {
        Some(StudySourceRef::Column { col } | StudySourceRef::Level { col, .. }) if *col < col_count => Some(*col),
        _ => None,
    };

    match &mut spec.kind {
        AnalysisKind::TwoGroupComparison(tg) => {
            // The default must never redirect a comparison the caller spelled out (`CB-2123`):
            // one-sample tests have no groups, and named columns are compared as named unless they
            // are the allocation column plus one response.
            if !has_explicit("mv_group_column")
                && tg.mv_group_column.is_none()
                && !tg.method.is_one_sample()
                && let Some(col) = valid_col(sd.allocation.as_ref())
                && tg.mv_response_column != Some(col)
            {
                match *spec.selected_data_sets.as_slice() {
                    [] => tg.mv_group_column = Some(col),
                    [a, b] if (a == col) != (b == col) => {
                        let response = if a == col { b } else { a };
                        if tg.mv_response_column.is_none_or(|r| r == response) {
                            tg.mv_group_column = Some(col);
                            tg.mv_response_column = Some(response);
                        }
                    }
                    _ => {}
                }
            }
        }
        AnalysisKind::CompetingRisks(cr) => {
            if !has_explicit("group_column")
                && cr.group_column.is_none()
                && let Some(col) = valid_col(sd.allocation.as_ref())
            {
                cr.group_column = Some(col);
            }
        }
        _ => {}
    }
}
