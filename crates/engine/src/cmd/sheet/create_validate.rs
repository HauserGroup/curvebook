//! Validation and strict deserialization helpers for `sheet.createData`.

use curvebook_doc::{ColumnDesignHint, SubcolumnMode, TableKind, XColumnMode};
use serde_json::Value;

use super::create_delete::CreateDataParams;
use crate::EngineError;
use crate::cmd::helpers::bad_input_ptr;
use crate::cmd::params::deserialize_strict;

pub(super) fn parse_column_design_hint(raw: Option<&Value>) -> Result<ColumnDesignHint, EngineError> {
    let Some(val) = raw else {
        return Ok(ColumnDesignHint::UnpairedReplicates);
    };
    if val.is_null() {
        return Ok(ColumnDesignHint::UnpairedReplicates);
    }
    if let Some(s) = val.as_str() {
        return match s.trim().to_ascii_lowercase().as_str() {
            "unpaired" | "unpaired_replicates" | "unpairedreplicates" => Ok(ColumnDesignHint::UnpairedReplicates),
            "paired" | "repeated" | "paired_repeated_measures" | "pairedrepeatedmeasures" => Ok(ColumnDesignHint::PairedRepeatedMeasures),
            "precomputed" | "precomputed_error" | "precomputederror" => Ok(ColumnDesignHint::PrecomputedError),
            other => Err(bad_input_ptr("/design_hint", format!("unsupported design_hint `{other}`"))),
        };
    }
    deserialize_strict::<ColumnDesignHint>(val, "/design_hint")
        .map_err(|err| bad_input_ptr("/design_hint", format!("invalid design_hint: {}", err.message)))
}

pub(super) fn parse_x_mode(raw: Option<&Value>) -> Result<XColumnMode, EngineError> {
    let Some(val) = raw else {
        return Ok(XColumnMode::default());
    };
    if val.is_null() {
        return Ok(XColumnMode::default());
    }
    if let Some(s) = val.as_str() {
        return match s.trim().to_ascii_lowercase().as_str() {
            "numbers" | "numeric" => Ok(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single }),
            "date" | "time" | "elapsed" | "date_or_elapsed_time" | "dateorelapsedtime" => {
                Ok(XColumnMode::DateOrElapsedTime { unit_label: String::from("Time") })
            }
            "sequence" | "generated" | "generated_sequence" => {
                Ok(XColumnMode::GeneratedSequence { start: 0.0, step: 1.0, progression: curvebook_doc::SequenceProgression::Arithmetic })
            }
            other => Err(bad_input_ptr("/x_mode", format!("unsupported x_mode `{other}`"))),
        };
    }
    deserialize_strict::<XColumnMode>(val, "/x_mode").map_err(|err| bad_input_ptr("/x_mode", format!("invalid x_mode: {}", err.message)))
}

pub(super) fn validate_create_data_params(parsed: &CreateDataParams, kind: TableKind) -> Result<(), EngineError> {
    let has_x_mode = parsed.x_mode.as_ref().is_some_and(|v| !v.is_null());
    let has_design_hint = parsed.design_hint.as_ref().is_some_and(|v| !v.is_null());

    if kind != TableKind::Xy {
        if has_x_mode {
            return Err(bad_input_ptr("/x_mode", format!("`x_mode` applies only to XY tables, not {kind:?}")));
        }
        if parsed.x_title.is_some() {
            return Err(bad_input_ptr("/x_title", format!("`x_title` applies only to XY tables, not {kind:?}")));
        }
    }
    if kind != TableKind::Column && has_design_hint {
        return Err(bad_input_ptr("/design_hint", format!("`design_hint` applies only to Column tables, not {kind:?}")));
    }
    if !matches!(kind, TableKind::Grouped | TableKind::Contingency) {
        if parsed.row_factor_title.is_some() {
            return Err(bad_input_ptr("/row_factor_title", format!("`row_factor_title` applies only to Grouped/Contingency tables, not {kind:?}")));
        }
        if parsed.column_factor_title.is_some() {
            return Err(bad_input_ptr(
                "/column_factor_title",
                format!("`column_factor_title` applies only to Grouped/Contingency tables, not {kind:?}"),
            ));
        }
    }
    if kind != TableKind::Survival {
        if parsed.time_title.is_some() {
            return Err(bad_input_ptr("/time_title", format!("`time_title` applies only to Survival tables, not {kind:?}")));
        }
        if parsed.event_code.is_some() {
            return Err(bad_input_ptr("/event_code", format!("`event_code` applies only to Survival tables, not {kind:?}")));
        }
        if parsed.censored_code.is_some() {
            return Err(bad_input_ptr("/censored_code", format!("`censored_code` applies only to Survival tables, not {kind:?}")));
        }
    }
    if kind != TableKind::MultipleVariables && parsed.variables.is_some() {
        return Err(bad_input_ptr("/variables", format!("`variables` applies only to MultipleVariables tables, not {kind:?}")));
    }
    if parsed.auto_info == Some(false) && parsed.info_sheet_id.is_some() {
        return Err(bad_input_ptr("/info_sheet_id", "`info_sheet_id` cannot be supplied when `auto_info` is `false`"));
    }
    if parsed.auto_graph == Some(false) && parsed.graph_sheet_id.is_some() {
        return Err(bad_input_ptr("/graph_sheet_id", "`graph_sheet_id` cannot be supplied when `auto_graph` is `false`"));
    }
    Ok(())
}

pub(super) fn validate_column_design_submode_compat(
    has_explicit_design: bool,
    has_explicit_submode: bool,
    design: &mut ColumnDesignHint,
    submode: SubcolumnMode,
) -> Result<(), EngineError> {
    if has_explicit_design && has_explicit_submode {
        if submode.is_pre_summarized() && *design != ColumnDesignHint::PrecomputedError {
            return Err(bad_input_ptr("/design_hint", "pre-summarized `subcolumn_mode` cannot be combined with a non-precomputed `design_hint`"));
        }
        if !submode.is_pre_summarized() && *design == ColumnDesignHint::PrecomputedError {
            return Err(bad_input_ptr("/design_hint", "`design_hint: precomputed` requires a pre-summarized `subcolumn_mode`"));
        }
    } else if submode.is_pre_summarized() {
        *design = ColumnDesignHint::PrecomputedError;
    } else if *design == ColumnDesignHint::PrecomputedError {
        *design = ColumnDesignHint::UnpairedReplicates;
    }
    Ok(())
}
