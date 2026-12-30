//! Info-sheet creation, data-sheet pairing, note, and shared constant commands
//! (`info.create`, `info.linkToDataSheet`, `info.setNote`, `info.setConstant`, `info.removeConstant`).

use curvebook_doc::{ConstantValue, DocError, ErrorCode, InfoSheet, MAX_SHEETS_PER_PROJECT, SheetId, validate_title};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::cmd::helpers::{
    bad_input, bad_input_ptr, clip_safe_title, ensure_sheet_not_frozen, next_unique_sheet_id, parse_sheet_id, require_data_sheet, require_info_sheet,
    require_info_sheet_mut, resolve_target_info_sheet_id, set_data_sheet_info_pairing, sheet_id_exists,
};
use crate::cmd::project::recalculate_dirty_with_links_and_warnings;
use crate::cmd::{CommandSpec, Ctx};
use crate::{CommandOutcome, EngineError};

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateInfoParams {
    /// Optional explicit InfoSheet ID (auto-generated if omitted).
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheet_id: Option<String>,
    /// Optional human-readable title for the new InfoSheet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Pre-seed standard laboratory metadata keys via `InfoSheet::new_preseeded` (default: true).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preseeded: Option<bool>,
    /// Optional unfrozen DataSheet ID to pair with the new InfoSheet.
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub linked_data_sheet_id: Option<String>,
    /// Optional initial Markdown experiment notes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    /// Select the newly created InfoSheet in the Navigator (default: true).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub select: Option<bool>,
}

pub(crate) fn exec_info_create(ctx: &mut Ctx<'_>, parsed: CreateInfoParams) -> Result<CommandOutcome, EngineError> {
    let next_count = ctx.session.doc.total_sheet_count().saturating_add(1);
    if next_count > MAX_SHEETS_PER_PROJECT {
        return Err(EngineError::from(DocError::TooManySheets { count: next_count, max: MAX_SHEETS_PER_PROJECT }));
    }

    let id = match parsed.sheet_id.as_deref() {
        Some(raw) => {
            let sid = parse_sheet_id(raw)?;
            if sheet_id_exists(&ctx.session.doc, &sid) {
                return Err(EngineError::with_code(ErrorCode::AlreadyExists, format!("sheet `{}` already exists", sid.as_str()))
                    .with_remediation("Choose a distinct `sheet_id` or omit it to auto-generate one."));
            }
            sid
        }
        None => next_unique_sheet_id(&ctx.session.doc, "info")?,
    };

    let linked_ds = match parsed.linked_data_sheet_id.as_deref() {
        Some(raw) => {
            let ds_id = parse_sheet_id(raw)?;
            let ds = require_data_sheet(&ctx.session.doc, &ds_id)?;
            ensure_sheet_not_frozen(ds)?;
            Some((ds_id, ds.title.clone()))
        }
        None => None,
    };

    let title = match parsed.title.as_deref() {
        Some(raw) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Err(bad_input_ptr("/title", "info sheet `title` must not be empty")
                    .with_remediation("Provide a non-empty `title` or omit it to auto-generate one."));
            }
            validate_title(trimmed)?;
            trimmed.to_owned()
        }
        None => match linked_ds.as_ref() {
            Some((_, ds_title)) => {
                let candidate = clip_safe_title(&format!("{ds_title} Info"));
                validate_title(&candidate)?;
                candidate
            }
            None => format!("Info {}", ctx.session.doc.info_sheets.len() + 1),
        },
    };

    let preseeded = parsed.preseeded.unwrap_or(true);
    let mut info = InfoSheet::new_preseeded(id.clone(), title.clone())?;
    if !preseeded {
        info.constants.clear();
    }
    if let Some(notes) = parsed.notes {
        info.notes_markdown = notes;
    }
    info.validate()?;

    ctx.session.doc.add_info_sheet(info)?;
    let linked_ds_id = linked_ds.map(|(ds_id, _)| ds_id);
    if let Some(ref ds_id) = linked_ds_id {
        let _ = set_data_sheet_info_pairing(&mut ctx.session.doc, ds_id, Some(&id));
    }

    let select = parsed.select.unwrap_or(true);
    if select {
        ctx.session.doc.select_in_navigator(&id)?;
    }

    let mut outcome = CommandOutcome::mutated(
        "info.create",
        "created info sheet",
        json!({
            "sheet_id": id.as_str(),
            "title": title,
            "preseeded": preseeded,
            "linked_data_sheet_id": linked_ds_id.as_ref().map(SheetId::as_str),
            "selected": select,
        }),
    );

    if let Some(ref ds_id) = linked_ds_id {
        let session = &mut *ctx.session;
        let seeds = [ds_id.clone(), id.clone()];
        let (recalc, link_warnings) =
            recalculate_dirty_with_links_and_warnings(&mut session.doc, &seeds, None, Some(ctx.cancelled), &mut session.recalc_fingerprints)?;
        recalc.attach_to_outcome(&mut outcome, link_warnings);
    } else if ctx.session.doc.info_sheets.len() == 1 && (!ctx.session.doc.result_sheets.is_empty() || !ctx.session.doc.graph_sheets.is_empty()) {
        let session = &mut *ctx.session;
        let (recalc, link_warnings) = recalculate_dirty_with_links_and_warnings(
            &mut session.doc,
            std::slice::from_ref(&id),
            None,
            Some(ctx.cancelled),
            &mut session.recalc_fingerprints,
        )?;
        recalc.attach_to_outcome(&mut outcome, link_warnings);
    }

    Ok(outcome)
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LinkInfoToDataSheetParams {
    /// Target unfrozen DataSheet ID to pair or unpair.
    #[schemars(length(min = 1))]
    pub data_sheet_id: String,
    /// Target InfoSheet ID to pair with, or null/omitted to unpair.
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub info_sheet_id: Option<String>,
}

pub(crate) fn exec_info_link_to_data_sheet(ctx: &mut Ctx<'_>, parsed: LinkInfoToDataSheetParams) -> Result<CommandOutcome, EngineError> {
    let data_id = parse_sheet_id(&parsed.data_sheet_id)?;
    let old_info_id = {
        let ds = require_data_sheet(&ctx.session.doc, &data_id)?;
        ensure_sheet_not_frozen(ds)?;
        ds.info_sheet_id.clone()
    };

    let target_info_id = match parsed.info_sheet_id.as_deref() {
        Some(raw) => {
            let iid = parse_sheet_id(raw)?;
            let _ = require_info_sheet(&ctx.session.doc, &iid)?;
            Some(iid)
        }
        None => None,
    };

    let changed = set_data_sheet_info_pairing(&mut ctx.session.doc, &data_id, target_info_id.as_ref());
    if !changed {
        return Ok(CommandOutcome {
            command_id: String::from("info.linkToDataSheet"),
            mutated: false,
            message: String::from("data sheet info pairing unchanged"),
            payload: json!({
                "data_sheet_id": data_id.as_str(),
                "info_sheet_id": target_info_id.as_ref().map(SheetId::as_str),
                "previous_info_sheet_id": old_info_id.as_ref().map(SheetId::as_str),
                "recalculated_sheets": 0,
            }),
            warnings: Vec::new(),
        });
    }

    let session = &mut *ctx.session;
    let (recalc, link_warnings) = recalculate_dirty_with_links_and_warnings(
        &mut session.doc,
        std::slice::from_ref(&data_id),
        None,
        Some(ctx.cancelled),
        &mut session.recalc_fingerprints,
    )?;

    let message = if target_info_id.is_some() { "paired data sheet with info sheet" } else { "unpaired data sheet from info sheet" };
    let mut outcome = CommandOutcome::mutated(
        "info.linkToDataSheet",
        message,
        json!({
            "data_sheet_id": data_id.as_str(),
            "info_sheet_id": target_info_id.as_ref().map(SheetId::as_str),
            "previous_info_sheet_id": old_info_id.as_ref().map(SheetId::as_str),
        }),
    );
    recalc.attach_to_outcome(&mut outcome, link_warnings);
    Ok(outcome)
}

fn resolve_optional_target_info_sheet_id(doc: &curvebook_doc::ProjectDocument, sheet_id: Option<&str>) -> Result<SheetId, EngineError> {
    if let Some(raw) = sheet_id {
        return resolve_target_info_sheet_id(doc, raw);
    }
    match doc.info_sheets.as_slice() {
        [] => Err(EngineError::with_code(ErrorCode::NotFound, "no info sheet exists in project")
            .with_remediation("Create an info sheet with `info.create` or specify `sheet_id`.")),
        [only] => Ok(only.id.clone()),
        many => Err(bad_input_ptr(
            "/sheet_id",
            format!("project has {} info sheets; specify `sheet_id` to choose which info sheet to target", many.len()),
        )
        .with_remediation("Pass an explicit `sheet_id` (an InfoSheet ID or paired DataSheet ID).")),
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetNoteParams {
    /// Optional target InfoSheet ID or paired DataSheet ID (defaults to the project's single InfoSheet when omitted).
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheet_id: Option<String>,
    /// Markdown note content to set or append.
    pub text: String,
    /// When true, append to existing notes instead of overwriting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub append: Option<bool>,
}

pub(crate) fn exec_info_set_note(ctx: &mut Ctx<'_>, parsed: SetNoteParams) -> Result<CommandOutcome, EngineError> {
    let info_id = resolve_optional_target_info_sheet_id(&ctx.session.doc, parsed.sheet_id.as_deref())?;
    let info = require_info_sheet_mut(&mut ctx.session.doc, &info_id)?;
    if parsed.append == Some(true) {
        if !info.notes_markdown.is_empty() && !parsed.text.is_empty() {
            info.notes_markdown.push('\n');
        }
        info.notes_markdown.push_str(&parsed.text);
    } else {
        info.notes_markdown = parsed.text;
    }

    Ok(CommandOutcome::mutated(
        "info.setNote",
        "updated info note",
        json!({
            "sheet_id": info_id.as_str(),
            "notes_len": info.notes_markdown.len(),
        }),
    ))
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetConstantParams {
    /// Optional target InfoSheet ID or paired DataSheet ID (defaults to the project's single InfoSheet when omitted).
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheet_id: Option<String>,
    /// Hookable constant name.
    #[schemars(length(min = 1))]
    pub name: String,
    /// Constant value (finite number, string, or null to clear).
    pub value: Value,
    /// Optional physical unit label.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "super::analysis::de_present_opt")]
    pub units: Option<Option<String>>,
    /// Optional value kind hint (`number`, `text`, or `date`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
}

fn parse_constant_value(value: Value, kind: Option<&str>) -> Result<ConstantValue, EngineError> {
    let normalized_kind = kind.map(|k| k.trim().to_ascii_lowercase());
    if let Some(ref k) = normalized_kind
        && !matches!(k.as_str(), "number" | "text" | "date" | "empty")
    {
        return Err(bad_input(format!("unsupported constant kind `{k}`")).with_remediation("Use `number`, `text`, `date`, or omit `kind`."));
    }

    match value {
        Value::Null => match normalized_kind.as_deref() {
            None | Some("empty") => Ok(ConstantValue::Empty),
            Some(other) => Err(bad_input(format!("info constant `value: null` conflicts with `kind: \"{other}\"`"))
                .with_remediation("Use `kind: \"empty\"` or omit `kind` when clearing a constant with `null`.")),
        },
        Value::Number(n) => {
            if let Some(other) = normalized_kind.as_deref()
                && other != "number"
            {
                return Err(bad_input(format!("numeric info constant `value` conflicts with `kind: \"{other}\"`"))
                    .with_remediation("Pass a string for `text`/`date`, `null` for `empty`, or omit `kind` for numbers."));
            }
            let f = n.as_f64().filter(|v| v.is_finite()).ok_or_else(|| bad_input("info constant numeric value must be finite"))?;
            Ok(ConstantValue::Number(f))
        }
        Value::String(s) => match normalized_kind.as_deref() {
            Some("empty") => Err(bad_input("string info constant `value` conflicts with `kind: \"empty\"`")
                .with_remediation("Pass `value: null` when clearing a constant with `kind: \"empty\"`.")),
            Some("date") => Ok(ConstantValue::Date(s)),
            Some("number") => {
                let parsed: f64 = s
                    .trim()
                    .parse()
                    .ok()
                    .filter(|v: &f64| v.is_finite())
                    .ok_or_else(|| bad_input(format!("constant string `{s}` is not a finite number")))?;
                Ok(ConstantValue::Number(parsed))
            }
            _ => Ok(ConstantValue::Text(s)),
        },
        _ => Err(bad_input("info constant `value` must be a finite number, string, or null").with_remediation("Pass a number, string, or null.")),
    }
}

pub(crate) fn exec_info_set_constant(ctx: &mut Ctx<'_>, parsed: SetConstantParams) -> Result<CommandOutcome, EngineError> {
    let info_id = resolve_optional_target_info_sheet_id(&ctx.session.doc, parsed.sheet_id.as_deref())?;
    let name = parsed.name.trim().to_owned();
    if name.is_empty() {
        return Err(bad_input("constant `name` must not be empty"));
    }
    let constant_value = parse_constant_value(parsed.value, parsed.kind.as_deref())?;
    let units = parsed.units.map(|u_opt| u_opt.map(|u| u.trim().to_owned()).filter(|u| !u.is_empty()));

    {
        let info = require_info_sheet_mut(&mut ctx.session.doc, &info_id)?;
        info.upsert_constant(name.clone(), constant_value, units)?;
    }

    let session = &mut *ctx.session;
    let (recalc, link_warnings) = recalculate_dirty_with_links_and_warnings(
        &mut session.doc,
        std::slice::from_ref(&info_id),
        None,
        Some(ctx.cancelled),
        &mut session.recalc_fingerprints,
    )?;
    let mut outcome = CommandOutcome::mutated(
        "info.setConstant",
        "updated info constant",
        json!({
            "sheet_id": info_id.as_str(),
            "name": name,
        }),
    );
    recalc.attach_to_outcome(&mut outcome, link_warnings);
    Ok(outcome)
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RemoveConstantParams {
    /// Optional target InfoSheet ID or paired DataSheet ID (defaults to the project's single InfoSheet when omitted).
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheet_id: Option<String>,
    /// Constant name to remove.
    #[schemars(length(min = 1))]
    pub name: String,
    /// Allow removing a non-existent constant without failing (default: false).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub if_exists: Option<bool>,
}

pub(crate) fn exec_info_remove_constant(ctx: &mut Ctx<'_>, parsed: RemoveConstantParams) -> Result<CommandOutcome, EngineError> {
    let info_id = resolve_optional_target_info_sheet_id(&ctx.session.doc, parsed.sheet_id.as_deref())?;
    let name = parsed.name.trim().to_owned();
    if name.is_empty() {
        return Err(bad_input("constant `name` must not be empty"));
    }
    let if_exists = parsed.if_exists.unwrap_or(false);

    let removed = {
        let info = require_info_sheet_mut(&mut ctx.session.doc, &info_id)?;
        info.remove_constant(&name)
    };
    if !removed {
        if !if_exists {
            return Err(EngineError::with_code(ErrorCode::NotFound, format!("constant `{name}` not found in info sheet `{}`", info_id.as_str()))
                .with_remediation("Verify the constant name or pass `if_exists: true` to ignore missing constants."));
        }
        return Ok(CommandOutcome {
            command_id: String::from("info.removeConstant"),
            mutated: false,
            message: String::from("info constant was not present"),
            payload: json!({
                "sheet_id": info_id.as_str(),
                "name": name,
                "removed": false,
                "recalculated_sheets": 0,
            }),
            warnings: Vec::new(),
        });
    }
    let session = &mut *ctx.session;
    let (recalc, link_warnings) = recalculate_dirty_with_links_and_warnings(
        &mut session.doc,
        std::slice::from_ref(&info_id),
        None,
        Some(ctx.cancelled),
        &mut session.recalc_fingerprints,
    )?;

    let mut outcome = CommandOutcome::mutated(
        "info.removeConstant",
        "removed info constant",
        json!({
            "sheet_id": info_id.as_str(),
            "name": name,
            "removed": true,
        }),
    );
    recalc.attach_to_outcome(&mut outcome, link_warnings);
    Ok(outcome)
}

/// Registered command specifications for the `info` group.
#[must_use]
pub fn specs() -> &'static [CommandSpec] {
    crate::cmd::command::INFO_SPECS
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicBool;

    use curvebook_doc::{DataSheet, InfoSheet, ProjectDocument, SheetId, TableArchetype, XyTable};
    use serde_json::json;

    use crate::cmd::Caller;

    use super::*;
    use crate::Session;

    fn new_session(title: &str) -> Session {
        Session::from_document(ProjectDocument::new(title).unwrap())
    }

    fn exec_cmd(session: &mut Session, id: &str, caller: Caller, params: Value) -> Result<CommandOutcome, EngineError> {
        let cancel = AtomicBool::new(false);
        session.execute_with_caller(id, params, caller, &cancel)
    }

    #[test]
    fn info_note_and_constant_resolve_via_data_sheet_or_info_sheet() {
        let mut session = new_session("Info Test");
        let info = InfoSheet::new_preseeded("info-1", "Assay Info").unwrap();
        session.doc.add_info_sheet(info).unwrap();
        let xy = XyTable::new(curvebook_doc::SubcolumnMode::Single, 1, 2).unwrap();
        let mut ds = DataSheet::new("data-1", "Dose", TableArchetype::Xy(xy)).unwrap();
        ds.info_sheet_id = Some(SheetId::new("info-1"));
        session.doc.add_data_sheet(ds).unwrap();

        let note_out = exec_cmd(&mut session, "info.setNote", Caller::Ui, json!({ "sheet_id": "data-1", "text": "Line 1" })).unwrap();
        assert!(note_out.mutated);
        assert_eq!(note_out.payload["sheet_id"], json!("info-1"));

        exec_cmd(&mut session, "info.setNote", Caller::Ui, json!({ "sheet_id": "info-1", "text": "Line 2", "append": true })).unwrap();
        assert_eq!(session.document().info_sheet(&SheetId::new("info-1")).unwrap().notes_markdown, "Line 1\nLine 2");

        let const_out =
            exec_cmd(&mut session, "info.setConstant", Caller::Mcp, json!({ "sheet_id": "data-1", "name": "Kd", "value": 12.5, "units": "nM" }))
                .unwrap();
        assert!(const_out.mutated);
        assert_eq!(const_out.payload["sheet_id"], json!("info-1"));
        assert_eq!(session.document().info_sheet(&SheetId::new("info-1")).unwrap().get_constant("Kd").unwrap().units.as_deref(), Some("nM"));

        let date_out = exec_cmd(
            &mut session,
            "info.setConstant",
            Caller::Ui,
            json!({ "sheet_id": "info-1", "name": "RunDate", "value": "2026-11-14", "kind": "date" }),
        )
        .unwrap();
        assert!(date_out.mutated);
        assert_eq!(
            session.document().info_sheet(&SheetId::new("info-1")).unwrap().get_constant("RunDate").unwrap().value,
            ConstantValue::Date(String::from("2026-11-14"))
        );

        let rm_out = exec_cmd(&mut session, "info.removeConstant", Caller::Mcp, json!({ "sheet_id": "data-1", "name": "Kd" })).unwrap();
        assert!(rm_out.mutated);
        assert_eq!(rm_out.payload["removed"], json!(true));

        let missing_err = exec_cmd(&mut session, "info.removeConstant", Caller::Mcp, json!({ "sheet_id": "data-1", "name": "Kd" })).unwrap_err();
        assert_eq!(missing_err.code, ErrorCode::NotFound);

        let rm_missing =
            exec_cmd(&mut session, "info.removeConstant", Caller::Mcp, json!({ "sheet_id": "data-1", "name": "Kd", "if_exists": true })).unwrap();
        assert!(!rm_missing.mutated);
        assert_eq!(rm_missing.payload["removed"], json!(false));

        let bad_val =
            exec_cmd(&mut session, "info.setConstant", Caller::Mcp, json!({ "sheet_id": "info-1", "name": "Bad", "value": true })).unwrap_err();
        assert_eq!(bad_val.code, ErrorCode::BadInput);
    }

    #[test]
    fn info_create_validates_bounds_and_supports_preseeded_standalone_and_paired() {
        let mut session = new_session("Info Create");
        // Standalone default creation: preseeded=true, select=true, auto ID & title
        let out1 = exec_cmd(&mut session, "info.create", Caller::Ui, json!({})).unwrap();
        assert!(out1.mutated);
        let id1 = out1.payload["sheet_id"].as_str().unwrap().to_owned();
        assert_eq!(out1.payload["preseeded"], json!(true));
        assert_eq!(out1.payload["selected"], json!(true));
        assert_eq!(out1.payload["linked_data_sheet_id"], Value::Null);
        assert_eq!(session.document().active_sheet_id.as_ref().map(SheetId::as_str), Some(id1.as_str()));
        let info1 = session.document().info_sheet(&SheetId::new(&id1)).unwrap();
        assert_eq!(info1.constants.len(), curvebook_doc::STANDARD_INFO_KEYS.len());

        // Custom unseeded + notes + select=false
        let out2 = exec_cmd(
            &mut session,
            "info.create",
            Caller::Mcp,
            json!({ "sheet_id": "info-custom", "title": "Protocol Notes", "preseeded": false, "notes": "# Run 1", "select": false }),
        )
        .unwrap();
        assert_eq!(out2.payload["sheet_id"], json!("info-custom"));
        assert_eq!(out2.payload["preseeded"], json!(false));
        assert_eq!(session.document().active_sheet_id.as_ref().map(SheetId::as_str), Some(id1.as_str()));
        let info2 = session.document().info_sheet(&SheetId::new("info-custom")).unwrap();
        assert!(info2.constants.is_empty());
        assert_eq!(info2.notes_markdown, "# Run 1");

        // Duplicate sheet_id rejected
        let dup_err = exec_cmd(&mut session, "info.create", Caller::Ui, json!({ "sheet_id": "info-custom" })).unwrap_err();
        assert_eq!(dup_err.code, ErrorCode::AlreadyExists);

        // Blank title rejected
        let empty_title = exec_cmd(&mut session, "info.create", Caller::Ui, json!({ "title": "   " })).unwrap_err();
        assert_eq!(empty_title.code, ErrorCode::BadInput);

        // Missing linked_data_sheet_id rejected
        let missing_ds = exec_cmd(&mut session, "info.create", Caller::Ui, json!({ "linked_data_sheet_id": "nope" })).unwrap_err();
        assert_eq!(missing_ds.code, ErrorCode::NotFound);

        // Frozen linked_data_sheet_id rejected
        exec_cmd(
            &mut session,
            "sheet.createData",
            Caller::Ui,
            json!({ "sheet_id": "d-frz", "kind": "column", "cols": 1, "rows": 2, "auto_info": false }),
        )
        .unwrap();
        exec_cmd(&mut session, "sheet.freeze", Caller::Ui, json!({ "sheet_id": "d-frz" })).unwrap();
        let frz_err = exec_cmd(&mut session, "info.create", Caller::Ui, json!({ "linked_data_sheet_id": "d-frz" })).unwrap_err();
        assert_eq!(frz_err.code, ErrorCode::FrozenSheet);

        // MAX_SHEETS_PER_PROJECT enforced
        while session.document().total_sheet_count() < MAX_SHEETS_PER_PROJECT {
            let sid = format!("pad-{}", session.document().total_sheet_count());
            session.doc.add_info_sheet(InfoSheet::new_preseeded(sid, "Pad").unwrap()).unwrap();
        }
        let limit_err = exec_cmd(&mut session, "info.create", Caller::Ui, json!({})).unwrap_err();
        assert_eq!(limit_err.code, ErrorCode::ResourceLimit);
    }

    #[test]
    fn info_create_and_link_to_data_sheet_recalculate_unscoped_info_hooks_and_sheet_delete_clears_link() {
        use curvebook_doc::{AnalysisKind, AnalysisSpec, CellCoord, HookSource, NormalizeAnchor, TransformAnalysisSpec};

        let mut session = new_session("Unscoped Info Hook Live Recalc");
        exec_cmd(
            &mut session,
            "sheet.createData",
            Caller::Ui,
            json!({ "sheet_id": "d1", "title": "Assay", "kind": "column", "cols": 1, "rows": 3, "auto_info": false, "auto_graph": false }),
        )
        .unwrap();
        exec_cmd(
            &mut session,
            "table.setCells",
            Caller::Ui,
            json!({ "sheet_id": "d1", "edits": [{ "row": 0, "col": 0, "value": 0.0 }, { "row": 1, "col": 0, "value": 50.0 }, { "row": 2, "col": 0, "value": 100.0 }] }),
        )
        .unwrap();

        // Create two info sheets with distinct values for `Scale`
        exec_cmd(&mut session, "info.create", Caller::Ui, json!({ "sheet_id": "info-a", "title": "Info A", "linked_data_sheet_id": "d1" })).unwrap();
        exec_cmd(&mut session, "info.setConstant", Caller::Ui, json!({ "sheet_id": "info-a", "name": "Scale", "value": 100.0 })).unwrap();
        exec_cmd(&mut session, "info.create", Caller::Ui, json!({ "sheet_id": "info-b", "title": "Info B", "select": false })).unwrap();
        exec_cmd(&mut session, "info.setConstant", Caller::Ui, json!({ "sheet_id": "info-b", "name": "Scale", "value": 200.0 })).unwrap();

        // Add a Normalize transform referencing UNSCOPED HookSource::InfoConstant { info_sheet_id: None, constant_name: "Scale" }
        let norm_spec = AnalysisSpec::new(
            "res-norm",
            "d1",
            AnalysisKind::Transform(TransformAnalysisSpec::Normalize {
                zero_anchor: NormalizeAnchor::FixedValue(0.0),
                hundred_anchor: NormalizeAnchor::Hooked(HookSource::InfoConstant { info_sheet_id: None, constant_name: String::from("Scale") }),
                output_percent: true,
                per_data_set: false,
            }),
        )
        .unwrap();
        exec_cmd(&mut session, "analysis.run", Caller::Ui, json!({ "sheet_id": "res-norm", "source_sheet_id": "d1", "spec": norm_spec })).unwrap();

        let norm_row1 = |s: &Session| -> Option<f64> {
            let rs = s.document().result_sheet(&SheetId::new("res-norm"))?;
            let ad = rs.analyzable_data.as_ref()?;
            ad.archetype.data_cell(CellCoord::new(1, 0, 0))?.active_number()
        };
        assert!((norm_row1(&session).unwrap() - 50.0).abs() < 1e-9, "50 / 100 * 100 = 50%");

        // Re-pair d1 -> info-b (Scale = 200): downstream unscoped hook must recalculate live to 25%!
        let link_b = exec_cmd(&mut session, "info.linkToDataSheet", Caller::Ui, json!({ "data_sheet_id": "d1", "info_sheet_id": "info-b" })).unwrap();
        assert!(link_b.mutated);
        assert_eq!(session.document().data_sheet(&SheetId::new("d1")).unwrap().info_sheet_id.as_ref().map(SheetId::as_str), Some("info-b"));
        assert!(!session.document().info_sheet(&SheetId::new("info-a")).unwrap().linked_data_sheets.contains(&SheetId::new("d1")));
        assert!(session.document().info_sheet(&SheetId::new("info-b")).unwrap().linked_data_sheets.contains(&SheetId::new("d1")));
        assert!((norm_row1(&session).unwrap() - 25.0).abs() < 1e-9, "50 / 200 * 100 = 25% after re-pairing");

        // Idempotent re-link is a non-mutating no-op
        let noop = exec_cmd(&mut session, "info.linkToDataSheet", Caller::Ui, json!({ "data_sheet_id": "d1", "info_sheet_id": "info-b" })).unwrap();
        assert!(!noop.mutated);

        // Unpair d1 (info_sheet_id: null): clears link & marks unscoped-hook result Failed cleanly
        let unpair = exec_cmd(&mut session, "info.linkToDataSheet", Caller::Ui, json!({ "data_sheet_id": "d1", "info_sheet_id": null })).unwrap();
        assert!(unpair.mutated);
        assert!(session.document().data_sheet(&SheetId::new("d1")).unwrap().info_sheet_id.is_none());
        assert!(!session.document().info_sheet(&SheetId::new("info-b")).unwrap().linked_data_sheets.contains(&SheetId::new("d1")));
        assert!(matches!(session.document().result_sheet(&SheetId::new("res-norm")).unwrap().status, curvebook_doc::ResultStatus::Failed { .. }));

        // Re-pair via `info.create { linked_data_sheet_id: "d1" }` + setConstant -> restores live calc,
        // and verify `sheet.delete` on the paired InfoSheet clears `d1.info_sheet_id` cleanly.
        exec_cmd(&mut session, "info.create", Caller::Ui, json!({ "sheet_id": "info-c", "linked_data_sheet_id": "d1" })).unwrap();
        exec_cmd(&mut session, "info.setConstant", Caller::Ui, json!({ "sheet_id": "info-c", "name": "Scale", "value": 50.0 })).unwrap();
        assert!((norm_row1(&session).unwrap() - 100.0).abs() < 1e-9, "50 / 50 * 100 = 100%");

        // Deleting paired InfoSheet with cascade: false is refused
        let ref_err = exec_cmd(&mut session, "sheet.delete", Caller::Ui, json!({ "sheet_id": "info-c", "cascade": false })).unwrap_err();
        assert_eq!(ref_err.code, ErrorCode::Conflict);

        // Deleting paired InfoSheet with default/cascade clears d1.info_sheet_id cleanly
        exec_cmd(&mut session, "sheet.delete", Caller::Ui, json!({ "sheet_id": "info-c" })).unwrap();
        assert!(session.document().info_sheet(&SheetId::new("info-c")).is_none());
        assert!(session.document().data_sheet(&SheetId::new("d1")).unwrap().info_sheet_id.is_none());
    }

    #[test]
    fn info_note_and_constant_omitted_sheet_id_resolves_zero_one_and_multiple_info_sheets() {
        let mut session = new_session("Omitted Info Sheet Target");

        // 0 InfoSheets -> NotFound for all 3 commands when sheet_id is omitted.
        for (cmd, params) in [
            ("info.setNote", json!({ "text": "hello" })),
            ("info.setConstant", json!({ "name": "TempC", "value": 37.0 })),
            ("info.removeConstant", json!({ "name": "TempC" })),
        ] {
            let err = exec_cmd(&mut session, cmd, Caller::Cli, params).expect_err(&format!("{cmd} with 0 info sheets must fail"));
            assert_eq!(err.code, ErrorCode::NotFound, "{cmd}: {err}");
        }

        // 1 InfoSheet -> omitted sheet_id targets that single InfoSheet cleanly.
        exec_cmd(&mut session, "info.create", Caller::Cli, json!({ "sheet_id": "info-only", "preseeded": false })).unwrap();
        let note_out = exec_cmd(&mut session, "info.setNote", Caller::Cli, json!({ "text": "Protocol note" })).unwrap();
        assert_eq!(note_out.payload["sheet_id"], json!("info-only"));
        assert_eq!(session.document().info_sheet(&SheetId::new("info-only")).unwrap().notes_markdown, "Protocol note");

        let set_out = exec_cmd(&mut session, "info.setConstant", Caller::Cli, json!({ "name": "TempC", "value": 37.0, "units": "C" })).unwrap();
        assert_eq!(set_out.payload["sheet_id"], json!("info-only"));
        assert_eq!(
            session.document().info_sheet(&SheetId::new("info-only")).unwrap().get_constant("TempC").unwrap().value,
            ConstantValue::Number(37.0)
        );

        let rm_out = exec_cmd(&mut session, "info.removeConstant", Caller::Cli, json!({ "name": "TempC" })).unwrap();
        assert_eq!(rm_out.payload["sheet_id"], json!("info-only"));
        assert!(session.document().info_sheet(&SheetId::new("info-only")).unwrap().get_constant("TempC").is_none());

        // 2+ InfoSheets -> omitted sheet_id returns BadInput with /sheet_id pointer; explicit sheet_id still works.
        exec_cmd(&mut session, "info.create", Caller::Cli, json!({ "sheet_id": "info-second", "preseeded": false })).unwrap();
        for (cmd, params) in [
            ("info.setNote", json!({ "text": "ambiguous" })),
            ("info.setConstant", json!({ "name": "TempC", "value": 25.0 })),
            ("info.removeConstant", json!({ "name": "TempC" })),
        ] {
            let err = exec_cmd(&mut session, cmd, Caller::Cli, params).expect_err(&format!("{cmd} with 2 info sheets must fail"));
            assert_eq!(err.code, ErrorCode::BadInput, "{cmd}: {err}");
            assert_eq!(err.details.as_ref().and_then(|d| d.get("pointer")).and_then(Value::as_str), Some("/sheet_id"));
        }
        let explicit_out =
            exec_cmd(&mut session, "info.setConstant", Caller::Cli, json!({ "sheet_id": "info-second", "name": "TempC", "value": 25.0 })).unwrap();
        assert_eq!(explicit_out.payload["sheet_id"], json!("info-second"));
    }
}
