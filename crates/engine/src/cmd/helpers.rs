//! Shared sheet lookup, table geometry, color, base64, and export helpers for engine commands.

use std::collections::{BTreeMap, HashMap, HashSet};

use curvebook_chart::ChartScene;
use curvebook_doc::{
    AnalysisSpec, DataSetColumn, DataSheet, GraphKind, GraphSheet, GraphSpec, InfoSheet, LayoutSheet, LayoutSpec, ProjectDocument, ResultCell,
    ResultSheet, ResultTab, SheetId, SubcolumnMode, TableArchetype, TableKind, VariableRole, validate_title,
};
use curvebook_format::MAX_ARCHIVE_FILE_BYTES;
use curvebook_palette::Rgba8;
use serde::Deserialize;
use serde::de::{DeserializeOwned, Deserializer};
use serde_json::{Value, json};

use crate::{Caller, EngineError, ErrorCode, ExternalPathPolicy, Session};

/// Maximum raw archive/export byte size allowed for inline `return_bytes: true` responses from
/// `Caller::Mcp` (`6 MiB` raw -> `~8 MiB` base64), checked before base64 encoding or disk writes.
pub const MAX_MCP_INLINE_RETURN_BYTES: usize = 6 * 1024 * 1024;

pub(crate) fn check_mcp_inline_return_budget(caller: Caller, return_bytes: bool, command_id: &str, raw_bytes_len: usize) -> Result<(), EngineError> {
    if return_bytes && caller == Caller::Mcp && raw_bytes_len > MAX_MCP_INLINE_RETURN_BYTES {
        return Err(EngineError::with_code(
            ErrorCode::ResourceLimit,
            format!(
                "`{command_id}` inline `return_bytes` payload ({raw_bytes_len} raw bytes) exceeds maximum MCP inline budget of {MAX_MCP_INLINE_RETURN_BYTES} bytes"
            ),
        )
        .with_remediation("Pass a guarded `path` with `return_bytes: false` to avoid oversized inline payloads.")
        .with_details(json!({
            "command_id": command_id,
            "bytes_len": raw_bytes_len,
            "max_inline_bytes": MAX_MCP_INLINE_RETURN_BYTES,
        })));
    }
    Ok(())
}

#[must_use]
pub(super) fn always_enabled(_session: &Session) -> bool {
    true
}

#[must_use]
pub(super) fn has_data_sheet(session: &Session) -> bool {
    !session.document().data_sheets.is_empty()
}

#[must_use]
pub(super) fn has_analyzable_data_sheet(session: &Session) -> bool {
    !session.document().data_sheets.is_empty() || session.document().result_sheets.iter().any(|r| r.analyzable_data.is_some())
}

#[must_use]
pub(super) fn has_graph_sheet(session: &Session) -> bool {
    !session.document().graph_sheets.is_empty()
}

#[must_use]
pub(super) fn has_result_sheet(session: &Session) -> bool {
    !session.document().result_sheets.is_empty()
}

#[must_use]
pub(super) fn has_layout_sheet(session: &Session) -> bool {
    !session.document().layout_sheets.is_empty()
}

#[must_use]
pub(super) fn has_graph_or_layout(session: &Session) -> bool {
    !session.document().graph_sheets.is_empty() || !session.document().layout_sheets.is_empty()
}

#[must_use]
pub(super) fn has_data_or_result_sheet(session: &Session) -> bool {
    !session.document().data_sheets.is_empty() || !session.document().result_sheets.is_empty()
}

#[must_use]
pub(super) fn has_exportable_sheet(session: &Session) -> bool {
    has_graph_or_layout(session)
}

#[must_use]
pub(super) fn has_docx_exportable_sheet(session: &Session) -> bool {
    has_graph_or_layout(session) || has_result_sheet(session)
}

#[must_use]
pub(super) fn has_nested_sheet(session: &Session) -> bool {
    session.document().data_sheets.iter().any(|ds| matches!(ds.archetype, TableArchetype::Nested(_)))
}

#[must_use]
pub(super) fn has_multivar_sheet(session: &Session) -> bool {
    session.document().data_sheets.iter().any(|ds| matches!(ds.archetype, TableArchetype::MultipleVariables(_)))
}

#[must_use]
pub(super) fn bad_input(msg: impl Into<String>) -> EngineError {
    EngineError::with_code(ErrorCode::BadInput, msg)
}

#[must_use]
pub(super) fn bad_input_ptr(pointer: &str, msg: impl Into<String>) -> EngineError {
    EngineError::with_code(ErrorCode::BadInput, msg).with_details(json!({ "pointer": pointer }))
}

/// Parse and validate a non-empty [`SheetId`].
///
/// # Errors
/// Returns [`EngineError`] with [`ErrorCode::BadInput`] if `raw` is not a valid sheet identifier.
pub fn parse_sheet_id(raw: &str) -> Result<SheetId, EngineError> {
    SheetId::try_new(raw).map_err(EngineError::from)
}

/// Return `true` if `id` is used by any sheet in `doc`.
#[must_use]
pub fn sheet_id_exists(doc: &ProjectDocument, id: &SheetId) -> bool {
    doc.data_sheet(id).is_some()
        || doc.info_sheet(id).is_some()
        || doc.result_sheet(id).is_some()
        || doc.graph_sheet(id).is_some()
        || doc.layout_sheet(id).is_some()
}

fn sanitize_id_prefix(raw: &str) -> String {
    let cleaned: String = raw.trim().chars().map(|ch| if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' { ch } else { '_' }).collect();
    if cleaned.trim_matches('_').is_empty() { String::from("sheet") } else { cleaned }
}

/// Generate a unique [`SheetId`] with `prefix` (e.g. `data_1`, `data_2`).
///
/// # Errors
/// Returns [`EngineError`] if no unique identifier could be allocated within bounds.
pub fn next_unique_sheet_id(doc: &ProjectDocument, prefix: &str) -> Result<SheetId, EngineError> {
    let base = sanitize_id_prefix(prefix);
    for idx in 1..=100_000_usize {
        let candidate = SheetId::try_new(format!("{base}_{idx}"))?;
        if !sheet_id_exists(doc, &candidate) {
            return Ok(candidate);
        }
    }
    Err(EngineError::with_code(ErrorCode::ResourceLimit, format!("exhausted unique sheet IDs for prefix `{prefix}`")))
}

/// Generate a unique [`SheetId`] based on `candidate` that does not collide with `doc` or `exclude`.
///
/// # Errors
/// Returns [`EngineError`] if no unique identifier could be allocated within bounds.
pub fn next_unique_sheet_id_excluding(doc: &ProjectDocument, candidate: &str, exclude: &[&SheetId]) -> Result<SheetId, EngineError> {
    let base = sanitize_id_prefix(candidate);
    let direct = SheetId::try_new(&base)?;
    if !sheet_id_exists(doc, &direct) && !exclude.contains(&&direct) {
        return Ok(direct);
    }
    for idx in 2..=100_000_usize {
        let trial = SheetId::try_new(format!("{base}_{idx}"))?;
        if !sheet_id_exists(doc, &trial) && !exclude.contains(&&trial) {
            return Ok(trial);
        }
    }
    Err(EngineError::with_code(ErrorCode::ResourceLimit, format!("exhausted unique sheet IDs for `{candidate}`")))
}

fn not_found_sheet_err(kind: &str, id: &SheetId) -> EngineError {
    EngineError::with_code(ErrorCode::NotFound, format!("{kind} `{id}` not found"))
        .with_details(json!({ "sheet_id": id.as_str(), "sheet_kind": kind }))
}

/// Look up an immutable [`DataSheet`] or return [`ErrorCode::NotFound`].
///
/// # Errors
/// Returns [`EngineError`] if no data sheet has `id`.
pub fn require_data_sheet<'a>(doc: &'a ProjectDocument, id: &SheetId) -> Result<&'a DataSheet, EngineError> {
    doc.data_sheet(id).ok_or_else(|| not_found_sheet_err("data sheet", id))
}

/// Borrow an analyzable [`DataSheet`] from either `doc.data_sheets` or a [`ResultSheet`]'s
/// `analyzable_data` secondary table (`Transform`, `Normalize`, `Transpose`, etc.).
///
/// # Errors
/// Returns [`EngineError`] with [`ErrorCode::NotFound`] if no sheet exists with `id`, or
/// [`ErrorCode::Conflict`] if `id` names a terminal [`ResultSheet`] with no analyzable table.
pub fn require_analyzable_data_sheet<'a>(doc: &'a ProjectDocument, id: &SheetId) -> Result<&'a DataSheet, EngineError> {
    if let Some(ds) = doc.data_sheet(id) {
        return Ok(ds);
    }
    if let Some(res) = doc.result_sheet(id) {
        return res.analyzable_data.as_ref().ok_or_else(|| {
            EngineError::with_code(
                ErrorCode::Conflict,
                format!("result sheet `{id}` has no primary analyzable table; extract a tabular result tab first with `sheet.extractResultTab`"),
            )
            .with_remediation("Use `sheet.extractResultTab` to copy a ResultTab into a reactive DataSheet, or choose an analyzable ResultSheet.")
            .with_details(json!({ "sheet_id": id.as_str() }))
        });
    }
    Err(not_found_sheet_err("data or analyzable result sheet", id))
}

/// Look up a mutable [`DataSheet`] or return [`ErrorCode::NotFound`].
///
/// # Errors
/// Returns [`EngineError`] if no data sheet has `id`.
pub fn require_data_sheet_mut<'a>(doc: &'a mut ProjectDocument, id: &SheetId) -> Result<&'a mut DataSheet, EngineError> {
    doc.data_sheet_mut(id).ok_or_else(|| not_found_sheet_err("data sheet", id))
}

/// Fail with [`ErrorCode::FrozenSheet`] if `sheet` is frozen.
///
/// # Errors
/// Returns [`EngineError`] when `sheet.frozen` is `true`.
pub fn ensure_sheet_not_frozen(sheet: &DataSheet) -> Result<(), EngineError> {
    if sheet.frozen {
        return Err(EngineError::with_code(ErrorCode::FrozenSheet, format!("data sheet `{}` is frozen", sheet.id))
            .with_details(json!({ "sheet_id": sheet.id.as_str() }))
            .with_remediation("Unfreeze the sheet before editing its contents or links."));
    }
    Ok(())
}

/// Look up a mutable [`DataSheet`] and fail if it does not exist or is frozen.
///
/// # Errors
/// Returns [`EngineError`] with [`ErrorCode::NotFound`] or [`ErrorCode::FrozenSheet`].
pub fn require_unfrozen_data_sheet_mut<'a>(doc: &'a mut ProjectDocument, id: &SheetId) -> Result<&'a mut DataSheet, EngineError> {
    let sheet = require_data_sheet_mut(doc, id)?;
    ensure_sheet_not_frozen(sheet)?;
    Ok(sheet)
}

/// Look up an immutable [`InfoSheet`] or return [`ErrorCode::NotFound`].
///
/// # Errors
/// Returns [`EngineError`] if no info sheet has `id`.
pub fn require_info_sheet<'a>(doc: &'a ProjectDocument, id: &SheetId) -> Result<&'a InfoSheet, EngineError> {
    doc.info_sheet(id).ok_or_else(|| not_found_sheet_err("info sheet", id))
}

/// Look up a mutable [`InfoSheet`] or return [`ErrorCode::NotFound`].
///
/// # Errors
/// Returns [`EngineError`] if no info sheet has `id`.
pub fn require_info_sheet_mut<'a>(doc: &'a mut ProjectDocument, id: &SheetId) -> Result<&'a mut InfoSheet, EngineError> {
    doc.info_sheet_mut(id).ok_or_else(|| not_found_sheet_err("info sheet", id))
}

/// Resolve the paired [`InfoSheet`] for a [`DataSheet`], if `ds.info_sheet_id` points to one in `doc`.
#[must_use]
pub fn resolve_info_sheet_for_data_sheet<'a>(doc: &'a ProjectDocument, ds: &DataSheet) -> Option<&'a InfoSheet> {
    ds.info_sheet_id.as_ref().and_then(|iid| doc.info_sheet(iid))
}

/// Resolve either an [`InfoSheet`] ID directly or a [`DataSheet`] ID whose paired `info_sheet_id` exists.
///
/// # Errors
/// Returns [`EngineError`] if `raw_id` is empty/invalid or no matching info sheet exists.
pub fn resolve_target_info_sheet_id(doc: &ProjectDocument, raw_id: &str) -> Result<SheetId, EngineError> {
    let id = parse_sheet_id(raw_id)?;
    if doc.info_sheet(&id).is_some() {
        return Ok(id);
    }
    if let Some(ds) = doc.data_sheet(&id)
        && let Some(paired) = &ds.info_sheet_id
        && doc.info_sheet(paired).is_some()
    {
        return Ok(paired.clone());
    }
    Err(not_found_sheet_err("info sheet", &id))
}

/// Locate vector indices of a target [`DataSheet`] and optional paired [`InfoSheet`] for split borrows.
///
/// # Errors
/// Returns [`EngineError`] with [`ErrorCode::NotFound`] if the data sheet is missing.
pub fn locate_target_and_info_indices(
    doc: &ProjectDocument,
    target_id: &SheetId,
    info_id: Option<&SheetId>,
) -> Result<(usize, Option<usize>), EngineError> {
    let target_idx = doc.data_sheets.iter().position(|d| &d.id == target_id).ok_or_else(|| not_found_sheet_err("data sheet", target_id))?;
    let info_idx = info_id.and_then(|iid| doc.info_sheets.iter().position(|i| &i.id == iid));
    Ok((target_idx, info_idx))
}

/// Look up an immutable [`ResultSheet`] or return [`ErrorCode::NotFound`].
///
/// # Errors
/// Returns [`EngineError`] if no result sheet has `id`.
pub fn require_result_sheet<'a>(doc: &'a ProjectDocument, id: &SheetId) -> Result<&'a ResultSheet, EngineError> {
    doc.result_sheet(id).ok_or_else(|| not_found_sheet_err("result sheet", id))
}

/// Look up a mutable [`ResultSheet`] or return [`ErrorCode::NotFound`].
///
/// # Errors
/// Returns [`EngineError`] if no result sheet has `id`.
pub fn require_result_sheet_mut<'a>(doc: &'a mut ProjectDocument, id: &SheetId) -> Result<&'a mut ResultSheet, EngineError> {
    doc.result_sheet_mut(id).ok_or_else(|| not_found_sheet_err("result sheet", id))
}

/// Select a tab by ID or title from a [`ResultSheet`], defaulting to the first tab.
///
/// # Errors
/// Returns [`EngineError`] with [`ErrorCode::NotFound`] if the requested tab is absent or sheet has no tabs.
pub fn select_result_tab<'a>(res: &'a ResultSheet, tab_id: Option<&str>) -> Result<&'a ResultTab, EngineError> {
    if let Some(tid) = tab_id {
        res.tabs.iter().find(|t| t.id == tid || t.title == tid).ok_or_else(|| {
            EngineError::with_code(ErrorCode::NotFound, format!("result tab `{tid}` not found"))
                .with_details(json!({ "sheet_id": res.id.as_str(), "tab_id": tid }))
        })
    } else {
        res.tabs.first().ok_or_else(|| {
            EngineError::with_code(ErrorCode::NotFound, format!("result sheet `{}` has no tabs", res.id))
                .with_details(json!({ "sheet_id": res.id.as_str() }))
        })
    }
}

/// Look up an immutable [`GraphSheet`] or return [`ErrorCode::NotFound`].
///
/// # Errors
/// Returns [`EngineError`] if no graph sheet has `id`.
pub fn require_graph_sheet<'a>(doc: &'a ProjectDocument, id: &SheetId) -> Result<&'a GraphSheet, EngineError> {
    doc.graph_sheet(id).ok_or_else(|| not_found_sheet_err("graph sheet", id))
}

/// Look up a mutable [`GraphSheet`] or return [`ErrorCode::NotFound`].
///
/// # Errors
/// Returns [`EngineError`] if no graph sheet has `id`.
pub fn require_graph_sheet_mut<'a>(doc: &'a mut ProjectDocument, id: &SheetId) -> Result<&'a mut GraphSheet, EngineError> {
    doc.graph_sheet_mut(id).ok_or_else(|| not_found_sheet_err("graph sheet", id))
}

/// Look up an immutable [`LayoutSheet`] or return [`ErrorCode::NotFound`].
///
/// # Errors
/// Returns [`EngineError`] if no layout sheet has `id`.
pub fn require_layout_sheet<'a>(doc: &'a ProjectDocument, id: &SheetId) -> Result<&'a LayoutSheet, EngineError> {
    doc.layout_sheet(id).ok_or_else(|| not_found_sheet_err("layout sheet", id))
}

/// Look up a mutable [`LayoutSheet`] or return [`ErrorCode::NotFound`].
///
/// # Errors
/// Returns [`EngineError`] if no layout sheet has `id`.
pub fn require_layout_sheet_mut<'a>(doc: &'a mut ProjectDocument, id: &SheetId) -> Result<&'a mut LayoutSheet, EngineError> {
    doc.layout_sheet_mut(id).ok_or_else(|| not_found_sheet_err("layout sheet", id))
}

/// Number of X subcolumns supported by `arch`.
#[must_use]
pub fn x_subcolumn_count(arch: &TableArchetype) -> usize {
    match arch {
        TableArchetype::Xy(t) => t.x_cells.first().map_or(1, Vec::len).max(1),
        TableArchetype::Survival(_) => 1,
        _ => 0,
    }
}

/// Number of subcolumns in Y column `col` of `arch`.
#[must_use]
pub fn column_subcolumn_count(arch: &TableArchetype, col: usize) -> usize {
    match arch {
        TableArchetype::Xy(t) => t.data_sets.get(col).map_or(1, DataSetColumn::subcolumn_count).max(1),
        TableArchetype::Column(t) => t.data_sets.get(col).map_or(1, DataSetColumn::subcolumn_count).max(1),
        TableArchetype::Grouped(t) => t.data_sets.get(col).map_or(1, DataSetColumn::subcolumn_count).max(1),
        TableArchetype::Contingency(t) => t.data_sets.get(col).map_or(1, DataSetColumn::subcolumn_count).max(1),
        TableArchetype::PartsOfWhole(t) => t.data_sets.get(col).map_or(1, DataSetColumn::subcolumn_count).max(1),
        TableArchetype::Survival(t) => t.cohorts.get(col).map_or(1, DataSetColumn::subcolumn_count).max(1),
        TableArchetype::Nested(t) => t.groups.get(col).map_or(1, curvebook_doc::NestedGroupColumn::biological_unit_count).max(1),
        TableArchetype::MultipleVariables(_) => 1,
    }
}

/// Compile a graph or layout [`ChartScene`] from `doc` for rendering/export.
///
/// # Errors
/// Returns [`EngineError`] if the sheet is missing, invalid, or fails compilation.
pub fn compile_sheet_scene(doc: &ProjectDocument, sheet_id: &SheetId) -> Result<ChartScene, EngineError> {
    crate::guard::run_guarded("compile_sheet_scene", || {
        if let Some(graph) = doc.graph_sheet(sheet_id) {
            return Ok(curvebook_chart::compile_graph(graph, doc)?);
        }
        if let Some(layout) = doc.layout_sheet(sheet_id) {
            return Ok(curvebook_chart::compile_layout(layout, doc)?);
        }
        Err(EngineError::with_code(ErrorCode::NotFound, format!("sheet `{sheet_id}` is not a graph or layout sheet"))
            .with_details(json!({ "sheet_id": sheet_id.as_str() })))
    })
}

/// Write exported bytes to a filesystem path atomically while enforcing `policy`.
///
/// # Errors
/// Returns [`EngineError`] with [`ErrorCode::PathEscape`] on policy violations,
/// [`ErrorCode::BadInput`] for empty or invalid paths, or [`ErrorCode::IoError`] on I/O failure.
pub fn write_output_file(policy: &ExternalPathPolicy, path: &str, bytes: &[u8]) -> Result<(), EngineError> {
    policy.write_atomic_bytes(path, bytes)
}

/// Encode binary bytes into standard RFC 4648 base64 without line wrapping.
#[must_use]
pub fn encode_base64(input: &[u8]) -> String {
    curvebook_platform::base64::encode(input)
}

/// Decode standard RFC 4648 base64 string (ignoring ASCII whitespace) up to `max_bytes` decoded bytes.
///
/// Enforces an early raw byte bound before scanning, rejects empty or whitespace-only inputs with
/// [`ErrorCode::BadInput`], and rejects payloads exceeding `max_bytes` with [`ErrorCode::ResourceLimit`].
///
/// # Errors
/// Returns [`EngineError`] with [`ErrorCode::BadInput`] if empty, length is invalid, or characters/padding
/// are invalid, or [`ErrorCode::ResourceLimit`] if the payload exceeds `max_bytes`.
pub fn decode_base64_capped(input: &str, max_bytes: usize, pointer: &str) -> Result<Vec<u8>, EngineError> {
    curvebook_platform::base64::decode_capped(input, max_bytes).map_err(|err| match err {
        curvebook_platform::Base64Error::MaxSizeExceeded { max_bytes } => {
            EngineError::with_code(ErrorCode::ResourceLimit, err.to_string()).with_details(json!({ "pointer": pointer, "max_bytes": max_bytes }))
        }
        curvebook_platform::Base64Error::Empty
        | curvebook_platform::Base64Error::InvalidLength { .. }
        | curvebook_platform::Base64Error::InvalidCharacter { .. }
        | curvebook_platform::Base64Error::InvalidPadding => {
            EngineError::with_code(ErrorCode::BadInput, err.to_string()).with_details(json!({ "pointer": pointer }))
        }
    })
}

/// Decode standard non-empty RFC 4648 base64 string (ignoring ASCII whitespace), capped at [`MAX_ARCHIVE_FILE_BYTES`].
///
/// # Errors
/// Returns [`EngineError`] with [`ErrorCode::BadInput`] if empty, length is invalid, or characters are invalid,
/// or [`ErrorCode::ResourceLimit`] if the payload exceeds [`MAX_ARCHIVE_FILE_BYTES`].
pub fn decode_base64(input: &str) -> Result<Vec<u8>, EngineError> {
    decode_base64_capped(input, MAX_ARCHIVE_FILE_BYTES, "/bytes_base64")
}

/// Parse a named color (`black`, `white`, `transparent`, `red`, `blue`, `green`, `orange`,
/// `purple`, `teal`, `gray`/`grey`) or hex color (`#RGB`, `#RGBA`, `#RRGGBB`, `#RRGGBBAA`, or
/// bare 6/8-digit `RRGGBB`/`RRGGBBAA`).
///
/// Short 3- and 4-digit hex forms require a leading `#` so bare words such as `"bad"` or `"dead"`
/// are rejected rather than interpreted as shorthand hex colors.
///
/// # Errors
/// Returns [`EngineError`] with [`ErrorCode::BadInput`] if `raw` is malformed.
pub fn parse_color_string(raw: &str) -> Result<Rgba8, EngineError> {
    let trimmed = raw.trim();
    match trimmed.to_ascii_lowercase().as_str() {
        "black" => return Ok(Rgba8::BLACK),
        "white" => return Ok(Rgba8::WHITE),
        "transparent" => return Ok(Rgba8::TRANSPARENT),
        "red" => return Ok(Rgba8::rgb(214, 39, 40)),
        "blue" => return Ok(Rgba8::rgb(31, 119, 180)),
        "green" => return Ok(Rgba8::rgb(44, 160, 44)),
        "orange" => return Ok(Rgba8::rgb(255, 127, 14)),
        "purple" => return Ok(Rgba8::rgb(148, 103, 189)),
        "teal" => return Ok(Rgba8::rgb(23, 190, 207)),
        "gray" | "grey" => return Ok(Rgba8::rgb(127, 127, 127)),
        _ => {}
    }
    let (has_hash, hex) = match trimmed.strip_prefix('#') {
        Some(rest) => (true, rest),
        None => (false, trimmed),
    };
    if !hex.is_ascii() {
        return Err(EngineError::with_code(ErrorCode::BadInput, format!("invalid hex color `{raw}`: non-ASCII characters")));
    }
    match (has_hash, hex.len()) {
        (true, 3 | 4) => parse_short_hex(hex, raw),
        (_, 6 | 8) => parse_long_hex(hex, raw),
        (true, _) => Err(EngineError::with_code(ErrorCode::BadInput, format!("invalid hex color `{raw}`: expected 3, 4, 6, or 8 hex digits"))),
        (false, _) => Err(EngineError::with_code(
            ErrorCode::BadInput,
            format!("invalid hex color `{raw}`: expected `#RGB`, `#RGBA`, `#RRGGBB`, `#RRGGBBAA`, or bare 6/8 hex digits"),
        )),
    }
}

/// Parse a data-table archetype token (`xy`, `column`, `grouped`, `contingency`, `survival`,
/// `parts_of_whole`, `multiple_variables`, `nested`) plus accepted aliases.
///
/// # Errors
/// Returns [`EngineError`] with [`ErrorCode::BadInput`] if `raw` does not match a known archetype.
pub(crate) fn parse_table_kind(raw: &str) -> Result<TableKind, EngineError> {
    let trimmed = raw.trim();
    let valid_edges = trimmed.starts_with(|c: char| c.is_ascii_alphabetic()) && trimmed.ends_with(|c: char| c.is_ascii_alphabetic());
    let norm: String =
        if valid_edges { trimmed.chars().filter(|c| !matches!(c, '_' | '-' | ' ')).map(|c| c.to_ascii_lowercase()).collect() } else { String::new() };
    match norm.as_str() {
        "xy" => Ok(TableKind::Xy),
        "column" | "col" => Ok(TableKind::Column),
        "grouped" | "group" | "twoway" => Ok(TableKind::Grouped),
        "contingency" => Ok(TableKind::Contingency),
        "survival" | "kaplanmeier" => Ok(TableKind::Survival),
        "partsofwhole" | "pie" => Ok(TableKind::PartsOfWhole),
        "multiplevariables" | "multi" | "multivar" | "multivariate" => Ok(TableKind::MultipleVariables),
        "nested" => Ok(TableKind::Nested),
        _ => Err(bad_input(format!("unsupported table archetype `{raw}`"))
            .with_remediation("Use one of: xy, column, grouped, contingency, survival, parts_of_whole, multiple_variables, nested.")),
    }
}

/// Parse a MultipleVariables column role token (`continuous`, `categorical`, `label`, `calculated`)
/// plus accepted aliases.
///
/// # Errors
/// Returns [`EngineError`] with [`ErrorCode::BadInput`] if `raw` does not match a known role.
pub(crate) fn parse_variable_role(raw: &str) -> Result<VariableRole, EngineError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "continuous" | "numeric" | "number" => Ok(VariableRole::Continuous),
        "categorical" | "category" | "factor" => Ok(VariableRole::Categorical),
        "label" | "identifier" | "id" | "text" => Ok(VariableRole::Label),
        "calculated" | "formula" => Ok(VariableRole::Calculated),
        _ => {
            Err(bad_input(format!("unsupported variable role `{raw}`")).with_remediation("Use continuous, categorical, label, calculated, or auto."))
        }
    }
}

/// Format current system wall-clock time as `"unix:<seconds>"`.
#[must_use]
pub(crate) fn current_utc_timestamp() -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0_u64, |dur| dur.as_secs());
    format!("unix:{secs}")
}

/// Validate an ISO-8601 UTC/offset timestamp or `unix:<seconds>` token using static per-month
/// day bounds (`Feb <= 29`, zero hand-rolled leap-year calendar arithmetic).
#[must_use]
pub(crate) fn is_valid_iso8601_utc_timestamp(raw: &str) -> bool {
    if let Some(secs) = raw.strip_prefix("unix:") {
        return !secs.is_empty() && secs.bytes().all(|b| b.is_ascii_digit());
    }
    let bytes = raw.as_bytes();
    if bytes.len() < 20 {
        return false;
    }
    // Core calendar + time prefix: YYYY-MM-DDTHH:MM:SS (or 't')
    let [_, _, _, _, b'-', _, _, b'-', _, _, b'T' | b't', _, _, b':', _, _, b':', ..] = bytes else {
        return false;
    };
    let parse_2 = |i: usize| -> Option<u32> {
        let s = raw.get(i..i + 2)?;
        if s.bytes().all(|b| b.is_ascii_digit()) { s.parse().ok() } else { None }
    };
    let Some(year_str) = raw.get(0..4).filter(|s| s.bytes().all(|b| b.is_ascii_digit())) else {
        return false;
    };
    if year_str.parse::<u32>().is_err() {
        return false;
    }
    let (Some(month), Some(day), Some(hour), Some(min), Some(sec)) = (parse_2(5), parse_2(8), parse_2(11), parse_2(14), parse_2(17)) else {
        return false;
    };
    let max_day = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => 29,
        _ => return false,
    };
    if !(1..=max_day).contains(&day) || hour > 23 || min > 59 || sec > 60 {
        return false;
    }
    let Some(mut rest) = raw.get(19..) else {
        return false;
    };
    if let Some(after_dot) = rest.strip_prefix('.') {
        let frac_len = after_dot.bytes().take_while(u8::is_ascii_digit).count();
        if frac_len == 0 || frac_len > 9 {
            return false;
        }
        let Some(after_frac) = after_dot.get(frac_len..) else {
            return false;
        };
        rest = after_frac;
    }
    if matches!(rest, "Z" | "z") {
        return true;
    }
    if let Some(off) = rest.strip_prefix('+').or_else(|| rest.strip_prefix('-'))
        && let Some((hh_str, mm_str)) = off.split_once(':')
        && hh_str.len() == 2
        && mm_str.len() == 2
    {
        let oh = hh_str.bytes().all(|b| b.is_ascii_digit()).then(|| hh_str.parse::<u32>().ok()).flatten();
        let om = mm_str.bytes().all(|b| b.is_ascii_digit()).then(|| mm_str.parse::<u32>().ok()).flatten();
        return matches!((oh, om), (Some(h), Some(m)) if h <= 23 && m <= 59);
    }
    false
}

/// Validate an optional caller-supplied UTC timestamp (`unix:<seconds>` or ISO-8601 UTC),
/// defaulting to [`current_utc_timestamp`] when omitted.
pub(crate) fn resolve_optional_utc_timestamp(raw: Option<&str>, field_name: &str) -> Result<String, EngineError> {
    match raw {
        Some(value) => {
            let trimmed = value.trim();
            let pointer = format!("/{field_name}");
            if trimmed.is_empty() {
                return Err(bad_input_ptr(&pointer, format!("`{field_name}` cannot be empty")));
            }
            validate_title(trimmed)?;
            if !is_valid_iso8601_utc_timestamp(trimmed) {
                return Err(bad_input_ptr(
                    &pointer,
                    format!("invalid `{field_name}` `{trimmed}`; expected ISO-8601 UTC timestamp (`YYYY-MM-DDTHH:MM:SSZ`) or `unix:<seconds>`"),
                ));
            }
            Ok(trimmed.to_owned())
        }
        None => Ok(current_utc_timestamp()),
    }
}

fn parse_short_hex(hex: &str, orig: &str) -> Result<Rgba8, EngineError> {
    let nibble = |byte: u8| -> Result<u8, EngineError> {
        let digit =
            char::from(byte).to_digit(16).ok_or_else(|| EngineError::with_code(ErrorCode::BadInput, format!("invalid hex color `{orig}`")))?;
        let v = digit as u8;
        Ok((v << 4) | v)
    };
    match hex.as_bytes() {
        [r, g, b] => Ok(Rgba8::rgba(nibble(*r)?, nibble(*g)?, nibble(*b)?, 255)),
        [r, g, b, a] => Ok(Rgba8::rgba(nibble(*r)?, nibble(*g)?, nibble(*b)?, nibble(*a)?)),
        _ => Err(EngineError::with_code(ErrorCode::BadInput, format!("invalid hex color `{orig}`"))),
    }
}

fn parse_long_hex(hex: &str, orig: &str) -> Result<Rgba8, EngineError> {
    let pair = |start: usize| -> Result<u8, EngineError> {
        let slice = hex.get(start..start + 2).ok_or_else(|| EngineError::with_code(ErrorCode::BadInput, format!("invalid hex color `{orig}`")))?;
        u8::from_str_radix(slice, 16).map_err(|_| EngineError::with_code(ErrorCode::BadInput, format!("invalid hex color `{orig}`")))
    };
    let r = pair(0)?;
    let g = pair(2)?;
    let b = pair(4)?;
    let a = if hex.len() == 8 { pair(6)? } else { 255 };
    Ok(Rgba8::rgba(r, g, b, a))
}

/// Remap embedded [`HookSource`] references inside `spec` via `curvebook_doc::remap_analysis_kind_references`.
pub(super) fn remap_analysis_hooks(spec: &mut AnalysisSpec, id_map: &HashMap<SheetId, SheetId>) {
    if id_map.is_empty() {
        return;
    }
    let btree: BTreeMap<SheetId, SheetId> = id_map.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    curvebook_doc::remap_analysis_kind_references(&mut spec.kind, &btree);
}

/// Remap inline template hook tokens (`{{info:...}}`, `{{result:...}}`, `{{scalar:...}}`) inside `text`.
pub(super) fn remap_inline_hook_tokens(text: &mut String, id_map: &HashMap<SheetId, SheetId>) {
    if id_map.is_empty() || !text.contains("{{") {
        return;
    }
    let btree: BTreeMap<SheetId, SheetId> = id_map.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    curvebook_doc::remap_inline_hook_tokens(text, &btree);
}

/// Remap all internal sheet IDs and inline template hook tokens inside a [`GraphSpec`].
pub(super) fn remap_graph_spec_references(spec: &mut GraphSpec, id_map: &HashMap<SheetId, SheetId>) {
    let btree: BTreeMap<SheetId, SheetId> = id_map.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    curvebook_doc::remap_graph_spec_references(spec, &btree);
}

/// Sanitize ASCII control characters into spaces or drop them for table titles and labels.
pub(crate) fn sanitize_title_controls(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if matches!(ch, '\n' | '\r' | '\t') {
            out.push(' ');
        } else if !ch.is_control() {
            out.push(ch);
        }
    }
    out
}

/// Clamp and sanitize a label/header string into a valid [`DataSetColumn`]/row title.
pub(crate) fn clip_safe_title(raw: &str) -> String {
    let cleaned = sanitize_title_controls(raw);
    if validate_title(&cleaned).is_ok() {
        return cleaned;
    }
    let mut clipped = String::new();
    for ch in cleaned.chars() {
        if clipped.len() + ch.len_utf8() > 180 {
            break;
        }
        clipped.push(ch);
    }
    clipped
}

fn apply_row_labels_in_span(row_titles: &mut [String], tab: &ResultTab, start_row: usize, new_rows: usize, prev_rows: Option<(usize, usize)>) {
    let new_end = start_row.saturating_add(new_rows);
    for (r, slot) in row_titles.iter_mut().enumerate() {
        if r >= start_row && r < new_end {
            let lbl = tab.row_labels.get(r - start_row).map(String::as_str).unwrap_or("").trim();
            *slot = if lbl.is_empty() { String::new() } else { clip_safe_title(lbl) };
        } else if let Some((prev_min_r, prev_max_r)) = prev_rows
            && r >= prev_min_r
            && r <= prev_max_r
        {
            slot.clear();
        }
    }
}

/// Apply column headers, row labels, and inferred text/label variable roles from `tab`
/// onto `sheet` within the newly placed region `[start_row..start_row+rows_placed, start_col..start_col+cols_placed]`,
/// clearing stale labels inside `prev_range` if the refreshed tab shrank while preserving any
/// manual column/row labels outside the linked footprint.
pub(crate) fn apply_result_tab_metadata_to_region(
    sheet: &mut DataSheet,
    tab: &ResultTab,
    prev_range: Option<curvebook_doc::SheetCellRange>,
    new_range: curvebook_doc::SheetCellRange,
    rows_placed: usize,
    cols_placed: usize,
) {
    let has_headers = !tab.column_headers.is_empty();
    let start_row = new_range.start.row.min(new_range.end.row);
    let start_col = new_range.start.col.min(new_range.end.col);
    let new_col_end = start_col.saturating_add(cols_placed);
    let prev_rows = prev_range.map(|r| (r.start.row.min(r.end.row), r.start.row.max(r.end.row)));
    let prev_cols = prev_range.map(|r| (r.start.col.min(r.end.col), r.start.col.max(r.end.col)));
    let apply_col_header = |idx: usize, title: &mut String| {
        if idx >= start_col && idx < new_col_end {
            let tab_col = idx - start_col;
            if let Some(hdr) = tab.column_headers.get(tab_col).map(|s| s.trim()) {
                if !hdr.is_empty() {
                    *title = clip_safe_title(hdr);
                } else if has_headers {
                    title.clear();
                }
            } else if has_headers {
                title.clear();
            }
        } else if let Some((prev_min_c, prev_max_c)) = prev_cols
            && idx >= prev_min_c
            && idx <= prev_max_c
        {
            title.clear();
        }
    };
    match &mut sheet.archetype {
        TableArchetype::Column(curvebook_doc::ColumnTable { data_sets, row_titles, .. })
        | TableArchetype::Grouped(curvebook_doc::GroupedTable { data_sets, row_titles, .. }) => {
            for (idx, ds) in data_sets.iter_mut().enumerate() {
                apply_col_header(idx, &mut ds.title);
            }
            apply_row_labels_in_span(row_titles, tab, start_row, rows_placed, prev_rows);
        }
        TableArchetype::MultipleVariables(mv) => {
            for (idx, var) in mv.variables.iter_mut().enumerate() {
                apply_col_header(idx, &mut var.title);
                if idx >= start_col && idx < new_col_end {
                    let tab_col = idx - start_col;
                    let col_has_text = tab.rows.iter().any(|row| {
                        matches!(row.get(tab_col), Some(ResultCell::Text(_) | ResultCell::Boolean(_) | ResultCell::ConfidenceInterval { .. }))
                    });
                    if col_has_text {
                        var.lock_role(VariableRole::Label);
                    }
                }
            }
            apply_row_labels_in_span(&mut mv.row_titles, tab, start_row, rows_placed, prev_rows);
        }
        _ => {}
    }
}

/// Apply column headers, row labels, and inferred text/label variable roles from `tab`
/// onto a freshly extracted `sheet` covering `[0..rows, 0..cols]`.
pub(crate) fn apply_result_tab_metadata_to_sheet(sheet: &mut DataSheet, tab: &ResultTab) {
    let tab_rows = tab.rows.len();
    let tab_cols = tab.rows.iter().map(Vec::len).max().unwrap_or(0).max(tab.column_headers.len());
    let new_range = curvebook_doc::SheetCellRange::new(
        curvebook_doc::CellCoord::new(0, 0, 0),
        curvebook_doc::CellCoord::new(tab_rows.saturating_sub(1), tab_cols.saturating_sub(1), 0),
    );
    apply_result_tab_metadata_to_region(sheet, tab, None, new_range, tab_rows, tab_cols);
}

/// Remap all internal sheet IDs and inline template hook tokens inside a [`LayoutSpec`].
pub(super) fn remap_layout_spec_references(spec: &mut LayoutSpec, id_map: &HashMap<SheetId, SheetId>) {
    let btree: BTreeMap<SheetId, SheetId> = id_map.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    curvebook_doc::remap_layout_spec_references(spec, &btree);
}

/// Ensure `data_id` is listed in `info_id.linked_data_sheets` without duplicating entries.
pub(super) fn link_data_sheet_to_info(doc: &mut ProjectDocument, info_id: &SheetId, data_id: &SheetId) {
    if let Some(info) = doc.info_sheet_mut(info_id)
        && !info.linked_data_sheets.contains(data_id)
    {
        info.linked_data_sheets.push(data_id.clone());
    }
}

/// Prune `deleted` sheet IDs from all `InfoSheet.linked_data_sheets` lists and ensure every
/// [`DataSheet`] with `info_sheet_id = Some(iid)` is recorded in `iid.linked_data_sheets`.
pub(super) fn sync_info_linked_data_sheets(doc: &mut ProjectDocument, deleted: &HashSet<SheetId>) {
    if !deleted.is_empty() {
        for info in &mut doc.info_sheets {
            info.linked_data_sheets.retain(|id| !deleted.contains(id));
        }
    }
    let pairs: Vec<(SheetId, SheetId)> =
        doc.data_sheets.iter().filter_map(|ds| ds.info_sheet_id.as_ref().map(|iid| (iid.clone(), ds.id.clone()))).collect();
    for (iid, ds_id) in pairs {
        link_data_sheet_to_info(doc, &iid, &ds_id);
    }
}

enum DirectBacking<'a> {
    DataSheet(&'a DataSheet),
    TerminalResult(&'a ResultSheet),
    Failed { sheet_id: SheetId, code: ErrorCode, message: String },
    NotFound,
}

fn resolve_direct_backing<'a>(data_sheets: &'a [DataSheet], result_sheets: &'a [ResultSheet], id: &SheetId) -> DirectBacking<'a> {
    if let Some(ds) = data_sheets.iter().find(|d| &d.id == id) {
        return DirectBacking::DataSheet(ds);
    }
    let Some(res) = result_sheets.iter().find(|r| &r.id == id) else {
        return DirectBacking::NotFound;
    };
    if let curvebook_doc::ResultStatus::Failed { code, message } = &res.status {
        return DirectBacking::Failed { sheet_id: res.id.clone(), code: *code, message: message.clone() };
    }
    if let Some(ref analyzable) = res.analyzable_data {
        return DirectBacking::DataSheet(analyzable);
    }
    let Some(mut cursor) = res.analysis.source_sheet_id.as_ref() else {
        return DirectBacking::TerminalResult(res);
    };
    let mut visited = std::collections::HashSet::new();
    visited.insert(&res.id);
    while visited.insert(cursor) {
        if data_sheets.iter().any(|d| &d.id == cursor) {
            break;
        }
        let Some(up) = result_sheets.iter().find(|r| &r.id == cursor) else {
            break;
        };
        if let curvebook_doc::ResultStatus::Failed { code, message } = &up.status {
            return DirectBacking::Failed { sheet_id: up.id.clone(), code: *code, message: message.clone() };
        }
        if up.analyzable_data.is_some() {
            break;
        }
        let Some(next) = up.analysis.source_sheet_id.as_ref() else {
            break;
        };
        cursor = next;
    }
    DirectBacking::TerminalResult(res)
}

fn failed_result_bounds_error(sheet_id: &SheetId, code: ErrorCode, message: &str) -> EngineError {
    EngineError::with_code(
        ErrorCode::Conflict,
        format!("cannot validate point override against failed result sheet `{sheet_id}` ({code}): {message}"),
    )
    .with_remediation("Fix or recalculate the failed analysis before editing point overrides on this graph.")
}

fn point_override_bounds_parts(
    data_sheets: &[DataSheet],
    result_sheets: &[ResultSheet],
    spec: &GraphSpec,
    series_index: usize,
) -> Result<(usize, usize), EngineError> {
    let result_row_upper = |res: &ResultSheet| -> usize {
        let origin_rows = res
            .analysis
            .source_sheet_id
            .as_ref()
            .and_then(|src| super::graph::resolve_source_data_sheet_slices(data_sheets, result_sheets, src))
            .map_or(0, |ds| ds.archetype.row_count());
        let tab_rows = res.tabs.iter().map(|t| t.rows.len()).max().unwrap_or(0);
        origin_rows.max(res.pairwise_comparisons.len()).max(tab_rows)
    };

    let result_col_and_subcols = |res: &ResultSheet, col: usize| -> (usize, usize) {
        res.analysis
            .source_sheet_id
            .as_ref()
            .and_then(|src| super::graph::resolve_source_data_sheet_slices(data_sheets, result_sheets, src))
            .map_or((1, 1), |ds| (ds.archetype.column_count().max(1), column_subcolumn_count(&ds.archetype, col)))
    };

    if !spec.series.is_empty() {
        let Some(series) = spec.series.get(series_index) else {
            return Err(EngineError::with_code(
                ErrorCode::BadInput,
                format!("`series_index` {series_index} is out of bounds for this graph's plotted series (series_count={})", spec.series.len()),
            ));
        };
        return match resolve_direct_backing(data_sheets, result_sheets, &series.source_sheet_id) {
            DirectBacking::DataSheet(ds) => Ok((ds.archetype.row_count(), column_subcolumn_count(&ds.archetype, series.data_set_index))),
            DirectBacking::TerminalResult(res) => {
                let (_cols, subcols) = result_col_and_subcols(res, series.data_set_index);
                Ok((result_row_upper(res), subcols))
            }
            DirectBacking::Failed { sheet_id, code, message } => Err(failed_result_bounds_error(&sheet_id, code, &message)),
            DirectBacking::NotFound => Err(EngineError::with_code(
                ErrorCode::NotFound,
                format!("source sheet `{}` for series `{series_index}` was not found", series.source_sheet_id),
            )),
        };
    }

    match spec.kind {
        GraphKind::MultipleVariables => match resolve_direct_backing(data_sheets, result_sheets, &spec.primary_source_sheet_id) {
            DirectBacking::DataSheet(ds) => {
                if series_index >= ds.archetype.column_count() {
                    return Err(EngineError::with_code(
                        ErrorCode::BadInput,
                        format!("`series_index` {series_index} exceeds column count {}", ds.archetype.column_count()),
                    ));
                }
                return Ok((ds.archetype.row_count(), column_subcolumn_count(&ds.archetype, series_index)));
            }
            DirectBacking::TerminalResult(res) => {
                if let Some(ds) = res
                    .analysis
                    .source_sheet_id
                    .as_ref()
                    .and_then(|src| super::graph::resolve_source_data_sheet_slices(data_sheets, result_sheets, src))
                {
                    if series_index >= ds.archetype.column_count() {
                        return Err(EngineError::with_code(
                            ErrorCode::BadInput,
                            format!("`series_index` {series_index} exceeds column count {}", ds.archetype.column_count()),
                        ));
                    }
                    return Ok((ds.archetype.row_count(), column_subcolumn_count(&ds.archetype, series_index)));
                }
            }
            DirectBacking::Failed { sheet_id, code, message } => return Err(failed_result_bounds_error(&sheet_id, code, &message)),
            DirectBacking::NotFound => {}
        },
        GraphKind::Diagnostic(_) => match resolve_direct_backing(data_sheets, result_sheets, &spec.primary_source_sheet_id) {
            DirectBacking::DataSheet(ds) => {
                if series_index >= ds.archetype.column_count().max(1) {
                    return Err(EngineError::with_code(
                        ErrorCode::BadInput,
                        format!("`series_index` {series_index} exceeds column count {}", ds.archetype.column_count()),
                    ));
                }
                return Ok((ds.archetype.row_count(), column_subcolumn_count(&ds.archetype, series_index)));
            }
            DirectBacking::TerminalResult(res) => {
                let (cols, subcols) = result_col_and_subcols(res, series_index);
                if series_index >= cols {
                    return Err(EngineError::with_code(
                        ErrorCode::BadInput,
                        format!("`series_index` {series_index} exceeds diagnostic source column count {cols}"),
                    ));
                }
                return Ok((result_row_upper(res), subcols));
            }
            DirectBacking::Failed { sheet_id, code, message } => return Err(failed_result_bounds_error(&sheet_id, code, &message)),
            DirectBacking::NotFound => {}
        },
        _ => {}
    }

    Err(EngineError::with_code(ErrorCode::BadInput, format!("`series_index` {series_index} is out of bounds: graph has no matching plotted series")))
}

/// Validate `(series_index, point_index, subcol)` against the target graph's plotted series and table bounds.
pub(super) fn validate_point_override_in_bounds(
    doc: &ProjectDocument,
    spec: &GraphSpec,
    series_index: usize,
    point_index: usize,
    subcol: Option<usize>,
) -> Result<(), EngineError> {
    let (row_count, subcol_count) = point_override_bounds_parts(&doc.data_sheets, &doc.result_sheets, spec, series_index)?;
    if point_index >= row_count {
        return Err(EngineError::with_code(
            ErrorCode::BadInput,
            format!("`point_index` {point_index} is out of bounds for series `{series_index}` (row_count={row_count})"),
        ));
    }
    if let Some(sc) = subcol
        && sc >= subcol_count
    {
        return Err(EngineError::with_code(
            ErrorCode::BadInput,
            format!("`subcol` {sc} is out of bounds for series `{series_index}` (subcol_count={subcol_count})"),
        ));
    }
    Ok(())
}

/// Remove any `PointStyleOverride` entries whose `(series_index, point_index, subcol)` is now out of bounds.
pub(crate) fn prune_out_of_bounds_point_overrides(doc: &mut ProjectDocument) {
    let ProjectDocument { data_sheets, result_sheets, graph_sheets, .. } = doc;
    for gs in graph_sheets {
        if gs.spec.point_overrides.is_empty() {
            continue;
        }
        let spec_snapshot = gs.spec.clone();
        gs.spec.point_overrides.retain(|ov| {
            let Ok((row_count, subcol_count)) = point_override_bounds_parts(data_sheets, result_sheets, &spec_snapshot, ov.series_index) else {
                return false;
            };
            ov.point_index < row_count && ov.subcol.is_none_or(|sc| sc < subcol_count)
        });
    }
}

fn active_series_row_len(ds: &DataSheet, col: usize) -> usize {
    let rows = ds.archetype.row_count();
    let subcols = column_subcolumn_count(&ds.archetype, col);
    for r in (0..rows).rev() {
        let has_y = (0..subcols).any(|s| ds.archetype.data_cell(curvebook_doc::CellCoord::new(r, col, s)).is_some_and(|c| !c.is_empty()));
        let has_x = match &ds.archetype {
            TableArchetype::Xy(xy) => match &xy.x_mode {
                curvebook_doc::XColumnMode::GeneratedSequence { .. } => true,
                _ => xy.x_cells.get(r).is_some_and(|row| row.iter().any(|c| !c.is_empty())),
            },
            TableArchetype::Survival(sv) => sv.times.get(r).is_some_and(|c| !c.is_empty()),
            _ => true,
        };
        if has_y && has_x {
            return r + 1;
        }
    }
    0
}

/// Record the active non-empty trailing length of each dataset column in `ds` prior to a cell edit
/// when any graph sheet holds per-point style overrides that might need pruning.
pub(crate) fn snapshot_active_series_lengths(doc: &ProjectDocument, sheet_id: &SheetId) -> Vec<usize> {
    if !doc.graph_sheets.iter().any(|gs| !gs.spec.point_overrides.is_empty()) {
        return Vec::new();
    }
    let Some(ds) = doc.data_sheet(sheet_id) else {
        return Vec::new();
    };
    (0..ds.archetype.column_count()).map(|col| active_series_row_len(ds, col)).collect()
}

/// Prune point overrides targeting trailing rows of `sheet_id` when an edit shortened active data.
pub(crate) fn prune_shortened_series_overrides(doc: &mut ProjectDocument, sheet_id: &SheetId, before_active: &[usize]) {
    if before_active.is_empty() || !doc.graph_sheets.iter().any(|gs| !gs.spec.point_overrides.is_empty()) {
        return;
    }
    let Some(ds) = doc.data_sheet(sheet_id) else {
        return;
    };
    let after_active: Vec<usize> = (0..ds.archetype.column_count()).map(|col| active_series_row_len(ds, col)).collect();
    let mut shortened_limits: HashMap<usize, usize> = HashMap::new();
    for (col, &before_len) in before_active.iter().enumerate() {
        let after_len = after_active.get(col).copied().unwrap_or(0);
        if after_len < before_len {
            shortened_limits.insert(col, after_len);
        }
    }
    if shortened_limits.is_empty() {
        return;
    }
    for gs in &mut doc.graph_sheets {
        if gs.spec.point_overrides.is_empty() {
            continue;
        }
        let series_list = gs.spec.series.clone();
        let primary_is_sheet = &gs.spec.primary_source_sheet_id == sheet_id;
        gs.spec.point_overrides.retain(|ov| {
            let data_col = if !series_list.is_empty() {
                let Some(series) = series_list.get(ov.series_index) else {
                    return true;
                };
                if series.source_sheet_id != *sheet_id {
                    return true;
                }
                series.data_set_index
            } else if primary_is_sheet {
                ov.series_index
            } else {
                return true;
            };
            shortened_limits.get(&data_col).is_none_or(|&limit| ov.point_index < limit)
        });
    }
}

/// Shift `PointStyleOverride::point_index` downward on all graphs targeting `sheet_id`
/// after `InsertRows` moves existing rows `start_row..` down by `inserted_rows`.
pub(super) fn shift_point_overrides_on_insert_rows(doc: &mut ProjectDocument, sheet_id: &SheetId, start_row: usize, inserted_rows: usize) {
    if inserted_rows == 0 {
        return;
    }
    for gs in &mut doc.graph_sheets {
        if gs.spec.point_overrides.is_empty() {
            continue;
        }
        let series_list = gs.spec.series.clone();
        let primary_is_sheet = &gs.spec.primary_source_sheet_id == sheet_id;
        for ov in &mut gs.spec.point_overrides {
            let targets_sheet = if !series_list.is_empty() {
                series_list.get(ov.series_index).is_some_and(|s| s.source_sheet_id == *sheet_id)
            } else {
                primary_is_sheet
            };
            if targets_sheet && ov.point_index >= start_row {
                ov.point_index = ov.point_index.saturating_add(inserted_rows);
            }
        }
    }
}

/// Remap `PointStyleOverride::point_index` on all graphs targeting `sheet_id`
/// after permuting rows via `inv_perm[old_row] = new_row`.
pub(super) fn remap_point_overrides_on_permute_rows(doc: &mut ProjectDocument, sheet_id: &SheetId, inv_perm: &[usize]) {
    if inv_perm.is_empty() {
        return;
    }
    for gs in &mut doc.graph_sheets {
        if gs.spec.point_overrides.is_empty() {
            continue;
        }
        let series_list = gs.spec.series.clone();
        let primary_is_sheet = &gs.spec.primary_source_sheet_id == sheet_id;
        for ov in &mut gs.spec.point_overrides {
            let targets_sheet = if !series_list.is_empty() {
                series_list.get(ov.series_index).is_some_and(|s| s.source_sheet_id == *sheet_id)
            } else {
                primary_is_sheet
            };
            if targets_sheet && let Some(&new_row) = inv_perm.get(ov.point_index) {
                ov.point_index = new_row;
            }
        }
    }
}

fn to_pascal_case(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut new_word = true;
    let mut prev_lower_or_digit = false;
    for ch in raw.chars() {
        if !ch.is_ascii_alphanumeric() {
            new_word = true;
            prev_lower_or_digit = false;
            continue;
        }
        if prev_lower_or_digit && ch.is_ascii_uppercase() {
            new_word = true;
        }
        if new_word {
            out.push(ch.to_ascii_uppercase());
            new_word = false;
        } else {
            out.push(ch.to_ascii_lowercase());
        }
        prev_lower_or_digit = ch.is_ascii_lowercase() || ch.is_ascii_digit();
    }
    out
}

/// Deserialize an enum from its canonical serde JSON form (PascalCase string or tagged object) or
/// a case/separator-insensitive string alias (snake_case, PascalCase, or stripped lowercase).
pub(super) fn parse_serde_enum<T: DeserializeOwned>(val: &Value, field_desc: &str) -> Result<T, EngineError> {
    if let Ok(parsed) = serde_json::from_value::<T>(val.clone()) {
        return Ok(parsed);
    }
    if let Some(raw) = val.as_str() {
        let trimmed = raw.trim();
        let snake = trimmed.to_ascii_lowercase().replace(['-', ' '], "_");
        if let Ok(parsed) = serde_json::from_value::<T>(Value::String(snake)) {
            return Ok(parsed);
        }
        let pascal = to_pascal_case(trimmed);
        if let Ok(parsed) = serde_json::from_value::<T>(Value::String(pascal)) {
            return Ok(parsed);
        }
        let compact: String = trimmed.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect();
        if let Ok(parsed) = serde_json::from_value::<T>(Value::String(compact)) {
            return Ok(parsed);
        }
    }
    Err(EngineError::with_code(ErrorCode::BadInput, format!("invalid {field_desc}: {val}")))
}

/// Convenience wrapper around [`parse_serde_enum`] for string slices.
pub(super) fn parse_serde_enum_str<T: DeserializeOwned>(raw: &str, field_desc: &str) -> Result<T, EngineError> {
    parse_serde_enum(&Value::String(raw.to_owned()), field_desc)
}

/// Deserialize a present patch field that rejects JSON `null` while allowing field omission via
/// `#[serde(default, deserialize_with = "de_some")]`.
pub(super) fn de_some<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(deserializer).map(Some)
}

/// Deserialize a typed JSON patch object (typically `#[serde(deny_unknown_fields)]`) with a
/// structured [`ErrorCode::BadInput`] diagnostic on type or unknown-field errors.
pub(super) fn deserialize_patch<T: DeserializeOwned>(val: &Value, context: &str) -> Result<T, EngineError> {
    if !val.is_object() {
        return Err(EngineError::with_code(ErrorCode::BadInput, format!("{context} must be a JSON object")));
    }
    serde_json::from_value(val.clone()).map_err(|err| EngineError::with_code(ErrorCode::BadInput, format!("invalid {context}: {err}")))
}

/// Parse a [`SubcolumnMode`] from an optional JSON value (string alias or serde-tagged object)
/// and replicate count, preserving archetype-aware handling of `replicates == 1`
/// ([`SubcolumnMode::RawReplicates(1)`] for `Grouped` and `Nested`, [`SubcolumnMode::Single`]
/// for all other archetypes).
///
/// # Errors
/// Returns [`EngineError`] with [`ErrorCode::BadInput`] if the mode string/object is invalid or
/// `replicates == 0` is supplied for a raw replicate mode.
pub(crate) fn parse_subcolumn_mode(raw: Option<&Value>, replicates: usize, kind: Option<TableKind>) -> Result<SubcolumnMode, EngineError> {
    let resolve_raw = |reps: usize| -> Result<SubcolumnMode, EngineError> {
        if reps == 0 {
            return Err(bad_input("`replicates` must be at least 1"));
        }
        if reps == 1 {
            match kind {
                Some(TableKind::Grouped | TableKind::Nested) => Ok(SubcolumnMode::RawReplicates(1)),
                _ => Ok(SubcolumnMode::Single),
            }
        } else {
            Ok(SubcolumnMode::RawReplicates(reps))
        }
    };

    let Some(val) = raw.filter(|v| !v.is_null()) else {
        if replicates == 0 {
            return Err(bad_input("`replicates` must be at least 1"));
        }
        return match kind {
            Some(TableKind::Grouped | TableKind::Nested) => Ok(SubcolumnMode::RawReplicates(replicates)),
            _ if replicates > 1 => Ok(SubcolumnMode::RawReplicates(replicates)),
            _ => Ok(SubcolumnMode::Single),
        };
    };

    if let Some(s) = val.as_str() {
        let norm: String = s.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect();
        return match norm.as_str() {
            "single" => Ok(SubcolumnMode::Single),
            "raw" | "rawreplicates" | "replicate" | "replicates" => resolve_raw(replicates),
            "meansd" => Ok(SubcolumnMode::MeanSd),
            "meansem" => Ok(SubcolumnMode::MeanSem),
            "meansdn" => Ok(SubcolumnMode::MeanSdN),
            "meansemn" => Ok(SubcolumnMode::MeanSemN),
            "meancv" | "meancvn" => Ok(SubcolumnMode::MeanCvN),
            "meanlowhigh" => Ok(SubcolumnMode::MeanLowHigh),
            "upperlower" | "upperlowerlimits" | "meanupperlower" => Ok(SubcolumnMode::UpperLowerLimits),
            "medianiqr" => Ok(SubcolumnMode::MedianIqr),
            _ => Err(bad_input(format!("unsupported subcolumn mode `{s}`")).with_remediation(
                "Use single, replicates, mean_sd, mean_sem, mean_sd_n, mean_sem_n, mean_cv_n, mean_low_high, upper_lower_limits, or median_iqr.",
            )),
        };
    }

    serde_json::from_value::<SubcolumnMode>(val.clone()).map_err(|err| bad_input(format!("invalid subcolumn_mode: {err}")))
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{ColumnDesignHint, ColumnTable, DataSheet, ProjectDocument};

    use super::*;

    #[test]
    fn lookup_and_frozen_helpers_emit_structured_codes() {
        let mut doc = ProjectDocument::default();
        let id = next_unique_sheet_id(&doc, "data").expect("id should generate");
        assert_eq!(id.as_str(), "data_1");

        let err = require_data_sheet(&doc, &id).expect_err("missing sheet");
        assert_eq!(err.code, ErrorCode::NotFound);

        let table = ColumnTable::new(ColumnDesignHint::default(), 2, 4).expect("column table");
        let mut ds = DataSheet::new(id.clone(), "Sample", TableArchetype::Column(table)).expect("valid data sheet");
        ds.frozen = true;
        doc.add_data_sheet(ds).expect("add data sheet");

        let frozen_err = require_unfrozen_data_sheet_mut(&mut doc, &id).expect_err("frozen sheet");
        assert_eq!(frozen_err.code, ErrorCode::FrozenSheet);
    }

    #[test]
    fn base64_and_color_roundtrip() {
        let payload = b"hello\x00world!";
        let encoded = encode_base64(payload);
        assert_eq!(decode_base64(&encoded).expect("decode"), payload);
        assert_eq!(decode_base64("abc").expect_err("bad len").code, ErrorCode::BadInput);

        assert_eq!(parse_color_string("#0F8").expect("short hex"), Rgba8::rgba(0x00, 0xFF, 0x88, 255));
        assert_eq!(parse_color_string("#11223344").expect("long hex"), Rgba8::rgba(0x11, 0x22, 0x33, 0x44));
        assert!(parse_color_string("not-a-color").expect_err("bad color").to_string().contains("invalid hex"));
    }

    #[test]
    fn parse_color_string_accepts_named_and_valid_hex_and_rejects_bare_short_words() {
        for (name, expected) in [
            ("black", Rgba8::BLACK),
            ("WHITE", Rgba8::WHITE),
            (" transparent ", Rgba8::TRANSPARENT),
            ("red", Rgba8::rgb(214, 39, 40)),
            ("blue", Rgba8::rgb(31, 119, 180)),
            ("green", Rgba8::rgb(44, 160, 44)),
            ("orange", Rgba8::rgb(255, 127, 14)),
            ("purple", Rgba8::rgb(148, 103, 189)),
            ("teal", Rgba8::rgb(23, 190, 207)),
            ("gray", Rgba8::rgb(127, 127, 127)),
            ("GREY", Rgba8::rgb(127, 127, 127)),
        ] {
            assert_eq!(parse_color_string(name).expect(name), expected, "named color `{name}`");
        }

        // Prefixed 3/4/6/8-digit hex and bare 6/8-digit hex are accepted.
        assert_eq!(parse_color_string("#0F8").expect("#RGB"), Rgba8::rgba(0x00, 0xFF, 0x88, 255));
        assert_eq!(parse_color_string("#0f8a").expect("#RGBA"), Rgba8::rgba(0x00, 0xFF, 0x88, 0xAA));
        assert_eq!(parse_color_string("#1F77B4").expect("#RRGGBB"), Rgba8::rgba(0x1F, 0x77, 0xB4, 255));
        assert_eq!(parse_color_string("#1F77B4CC").expect("#RRGGBBAA"), Rgba8::rgba(0x1F, 0x77, 0xB4, 0xCC));
        assert_eq!(parse_color_string("1F77B4").expect("bare RRGGBB"), Rgba8::rgba(0x1F, 0x77, 0xB4, 255));
        assert_eq!(parse_color_string("  1f77b4cc ").expect("bare RRGGBBAA"), Rgba8::rgba(0x1F, 0x77, 0xB4, 0xCC));

        // Bare 3/4-digit words and malformed strings must be rejected with `invalid hex`.
        for invalid in ["bad", "dead", "cafe", "beef", "0F8", "0f8a", "", "#", "#12", "#12345", "#ggg", "zzzzzz", "#a€bb", "not-a-color"] {
            let err = parse_color_string(invalid).expect_err(invalid);
            assert_eq!(err.code, ErrorCode::BadInput, "wrong code for `{invalid}`");
            assert!(err.message().contains("invalid hex"), "expected `invalid hex` in `{}` for `{invalid}`", err.message());
        }
    }

    #[test]
    fn parse_table_kind_and_variable_role_accept_unified_aliases_and_reject_invalid() {
        for (token, expected) in [
            ("xy", TableKind::Xy),
            (" XY ", TableKind::Xy),
            ("column", TableKind::Column),
            ("col", TableKind::Column),
            ("grouped", TableKind::Grouped),
            ("group", TableKind::Grouped),
            ("twoway", TableKind::Grouped),
            ("two_way", TableKind::Grouped),
            ("Two-Way", TableKind::Grouped),
            ("Two Way", TableKind::Grouped),
            ("contingency", TableKind::Contingency),
            ("survival", TableKind::Survival),
            ("kaplan_meier", TableKind::Survival),
            ("kaplanmeier", TableKind::Survival),
            ("Kaplan-Meier", TableKind::Survival),
            ("parts_of_whole", TableKind::PartsOfWhole),
            ("parts-of-whole", TableKind::PartsOfWhole),
            ("PartsOfWhole", TableKind::PartsOfWhole),
            ("Parts of Whole", TableKind::PartsOfWhole),
            ("pie", TableKind::PartsOfWhole),
            ("multiple_variables", TableKind::MultipleVariables),
            ("multiple-variables", TableKind::MultipleVariables),
            ("MultipleVariables", TableKind::MultipleVariables),
            ("multi", TableKind::MultipleVariables),
            ("multivar", TableKind::MultipleVariables),
            ("multivariate", TableKind::MultipleVariables),
            ("nested", TableKind::Nested),
        ] {
            assert_eq!(parse_table_kind(token).expect(token), expected, "table kind `{token}`");
        }
        for invalid in ["", "   ", "_xy_", "xy!", "unknown"] {
            assert_eq!(parse_table_kind(invalid).expect_err(invalid).code, ErrorCode::BadInput);
        }

        for (token, expected) in [
            ("continuous", VariableRole::Continuous),
            ("numeric", VariableRole::Continuous),
            ("number", VariableRole::Continuous),
            (" NUMBER ", VariableRole::Continuous),
            ("categorical", VariableRole::Categorical),
            ("category", VariableRole::Categorical),
            ("factor", VariableRole::Categorical),
            ("label", VariableRole::Label),
            ("identifier", VariableRole::Label),
            ("id", VariableRole::Label),
            ("text", VariableRole::Label),
            ("calculated", VariableRole::Calculated),
            ("formula", VariableRole::Calculated),
        ] {
            assert_eq!(parse_variable_role(token).expect(token), expected, "variable role `{token}`");
        }
        for invalid in ["", "auto", "unknown_role"] {
            assert_eq!(parse_variable_role(invalid).expect_err(invalid).code, ErrorCode::BadInput);
        }

        let ts = current_utc_timestamp();
        let secs = ts.strip_prefix("unix:").expect("unix:<seconds> prefix");
        assert!(!secs.is_empty() && secs.bytes().all(|b| b.is_ascii_digit()), "unexpected timestamp `{ts}`");
    }
}
