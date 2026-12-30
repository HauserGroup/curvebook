//! Shared sheet lookup, table geometry, color, base64, and export helpers for engine commands.

use std::collections::HashSet;

use curvebook_chart::ChartScene;
use curvebook_doc::{
    DataSetColumn, DataSheet, GraphSheet, InfoSheet, LayoutSheet, ProjectDocument, ResultCell, ResultSheet, ResultTab, SheetId, SubcolumnMode,
    TableArchetype, TableKind, VariableRole, validate_title,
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
/// An exact match wins; titles are otherwise compared without regard to ASCII case, so scripts
/// written before a title was re-cased keep working.
///
/// # Errors
/// Returns [`EngineError`] with [`ErrorCode::NotFound`] if the requested tab is absent or sheet has no tabs.
pub fn select_result_tab<'a>(res: &'a ResultSheet, tab_id: Option<&str>) -> Result<&'a ResultTab, EngineError> {
    if let Some(tid) = tab_id {
        let exact = res.tabs.iter().find(|t| t.id == tid || t.title == tid);
        exact.or_else(|| res.tabs.iter().find(|t| t.title.eq_ignore_ascii_case(tid))).ok_or_else(|| {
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

/// Ensure `data_id` is listed in `info_id.linked_data_sheets` without duplicating entries.
pub(super) fn link_data_sheet_to_info(doc: &mut ProjectDocument, info_id: &SheetId, data_id: &SheetId) {
    if let Some(info) = doc.info_sheet_mut(info_id)
        && !info.linked_data_sheets.contains(data_id)
    {
        info.linked_data_sheets.push(data_id.clone());
    }
}

/// Pair or unpair `data_id` with `new_info_id`, keeping both `DataSheet::info_sheet_id` and
/// every `InfoSheet::linked_data_sheets` list bidirectionally consistent.
///
/// Returns `true` if any pairing field or reverse link changed.
pub(super) fn set_data_sheet_info_pairing(doc: &mut ProjectDocument, data_id: &SheetId, new_info_id: Option<&SheetId>) -> bool {
    let mut changed = false;
    if let Some(ds) = doc.data_sheet_mut(data_id)
        && ds.info_sheet_id.as_ref() != new_info_id
    {
        ds.info_sheet_id = new_info_id.cloned();
        changed = true;
    }
    for info in &mut doc.info_sheets {
        if new_info_id == Some(&info.id) {
            if !info.linked_data_sheets.contains(data_id) {
                info.linked_data_sheets.push(data_id.clone());
                changed = true;
            }
        } else {
            let before = info.linked_data_sheets.len();
            info.linked_data_sheets.retain(|id| id != data_id);
            if info.linked_data_sheets.len() != before {
                changed = true;
            }
        }
    }
    changed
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

pub(crate) use super::graph::point_overrides::{
    doc_has_point_overrides_for_sheet, prune_out_of_bounds_point_overrides, prune_shortened_series_overrides, remap_point_overrides_on_delete_rows,
    remap_point_overrides_on_permute_rows, shift_point_overrides_on_insert_rows, snapshot_active_series_lengths, validate_point_override_in_bounds,
};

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
    match crate::cmd::params::deserialize_strict::<T>(val, "") {
        Ok(parsed) => return Ok(parsed),
        Err(err) if val.is_object() => {
            return Err(EngineError::with_code(ErrorCode::BadInput, format!("invalid {field_desc}: {}", err.message)));
        }
        Err(_) => {}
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
    crate::cmd::params::deserialize_strict(val, "").map_err(|err| {
        let inner = err.into_inner();
        let mut mapped = EngineError::with_code(ErrorCode::BadInput, format!("invalid {context}: {}", inner.message));
        mapped.details = inner.details;
        mapped
    })
}

/// Parse a [`SubcolumnMode`] from an optional JSON value (string alias or serde-tagged object)
/// and replicate count, preserving archetype-aware handling of `replicates == 1`
/// ([`SubcolumnMode::RawReplicates(1)`] for `Grouped` and `Nested`, [`SubcolumnMode::Single`]
/// for all other archetypes).
///
/// # Errors
/// Returns [`EngineError`] with [`ErrorCode::BadInput`] if the mode string/object is invalid,
/// `replicates == 0` is supplied for a raw replicate mode, or a table that can hold replicate
/// subcolumns is asked for raw replicates without saying how many (`replicates: None`).
pub(crate) fn parse_subcolumn_mode(raw: Option<&Value>, replicates: Option<usize>, kind: Option<TableKind>) -> Result<SubcolumnMode, EngineError> {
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
        let replicates = replicates.unwrap_or(1);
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
            "single" => {
                if replicates.is_some() {
                    return Err(bad_input_ptr("/replicates", "`replicates` cannot be combined with `subcolumn_mode: \"single\"`"));
                }
                Ok(SubcolumnMode::Single)
            }
            "raw" | "rawreplicates" | "replicate" | "replicates" => {
                if let Some(0) = replicates {
                    return Err(bad_input_ptr("/replicates", "`replicates` must be at least 1"));
                }
                if let Some(k) = kind
                    && !k.allows_subcolumn_mode(SubcolumnMode::RawReplicates(2))
                {
                    return Err(EngineError::from(curvebook_doc::DocError::IncompatibleSubcolumnMode {
                        archetype: k,
                        mode: SubcolumnMode::RawReplicates(replicates.unwrap_or(1)),
                    }));
                }
                match replicates {
                    Some(reps) => resolve_raw(reps),
                    None => Err(bad_input_ptr("/replicates", format!("subcolumn mode `{s}` needs the number of replicates per data set"))
                        .with_remediation(r#"Add the count, for example `"replicates": 3`, or pass `"subcolumn_mode": {"RawReplicates": 3}`."#)),
                }
            }
            "meansd" | "meansem" | "meansdn" | "meansemn" | "meancv" | "meancvn" | "meanlowhigh" | "upperlower" | "upperlowerlimits"
            | "meanupperlower" | "medianiqr" => {
                if replicates.is_some() {
                    return Err(bad_input_ptr(
                        "/replicates",
                        format!("`replicates` cannot be combined with pre-summarized `subcolumn_mode: \"{s}\"`"),
                    ));
                }
                Ok(match norm.as_str() {
                    "meansd" => SubcolumnMode::MeanSd,
                    "meansem" => SubcolumnMode::MeanSem,
                    "meansdn" => SubcolumnMode::MeanSdN,
                    "meansemn" => SubcolumnMode::MeanSemN,
                    "meancv" | "meancvn" => SubcolumnMode::MeanCvN,
                    "meanlowhigh" => SubcolumnMode::MeanLowHigh,
                    "upperlower" | "upperlowerlimits" | "meanupperlower" => SubcolumnMode::UpperLowerLimits,
                    _ => SubcolumnMode::MedianIqr,
                })
            }
            _ => Err(bad_input(format!("unsupported subcolumn mode `{s}`")).with_remediation(
                "Use single, replicates, mean_sd, mean_sem, mean_sd_n, mean_sem_n, mean_cv_n, mean_low_high, upper_lower_limits, or median_iqr.",
            )),
        };
    }

    if replicates.is_some() {
        return Err(bad_input_ptr("/replicates", "`replicates` cannot be combined with a structured `subcolumn_mode` value"));
    }
    crate::cmd::params::deserialize_strict::<SubcolumnMode>(val, "/subcolumn_mode")
        .map_err(|err| bad_input_ptr("/subcolumn_mode", format!("invalid subcolumn_mode: {}", err.message)))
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
    fn select_result_tab_ignores_title_case_but_prefers_an_exact_match() {
        let tab = |id: &str, title: &str| -> ResultTab {
            serde_json::from_value(json!({
                "id": id, "title": title, "kind": "MainSummary", "column_headers": [], "row_labels": [], "rows": [], "footnotes": []
            }))
            .expect("result tab")
        };
        let kind = curvebook_doc::AnalysisKind::OneWayAnova(Default::default());
        let spec = curvebook_doc::AnalysisSpec::new("r", "d", kind).expect("analysis spec");
        let mut res = ResultSheet::new(spec).expect("result sheet");
        res.tabs = vec![tab("a", "Best-Fit Values"), tab("b", "best-fit values"), tab("c", "Residuals")].into();

        // The title used before result tabs were re-cased still resolves.
        assert_eq!(select_result_tab(&res, Some("residuals")).expect("old title").id, "c");
        assert_eq!(select_result_tab(&res, Some("best-fit values")).expect("exact title").id, "b");
        assert_eq!(select_result_tab(&res, Some("Best-fit Values")).expect("first match").id, "a");
        // Ids stay case-sensitive.
        assert_eq!(select_result_tab(&res, Some("C")).expect_err("unknown tab").code, ErrorCode::NotFound);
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
