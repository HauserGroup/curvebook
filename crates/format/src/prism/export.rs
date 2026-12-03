//! Clean-room data-only `.prism` structural archive writer (§6.3).
//!
//! Controlled clean-room write probes (Set C, Set D, and Set E) confirmed that omitting
//! `data/tables/<uid>/data.dt` and `misc/used_fonts.bin` does not prevent external `.prism`
//! readers from opening all eight data-table archetypes, linked info sheets, and sheet-level
//! floating notes. Editable graphs and layouts still require proprietary `PCFFGRA4` binary blobs
//! (`data.bin`), and uncalculated analysis write-back without `parameters.dt` triggered recovery;
//! analyses, graphs, and layouts therefore remain in `.curvebook` and are listed explicitly in
//! [`preflight_archive_export`] and [`ArchiveExportReport::warnings`].
//!
//! [`export_prism_bytes`] produces a deterministic, clean-room ID-indexed ZIP container matching
//! the open UTF-8 JSON/CSV schema of external `.prism` archives (schema `$id` paths, uppercase
//! deterministic UUIDs, `fenID`, `DriverReplicate` / `SeriesReplicate` / `VariableDataSet`
//! descriptors, inferred decimal precision, `HIDE_ROW_TITLES` and `DATASETS_USES_OWN_TITLES`
//! flags, `hh:mm:ss` `timeSpan` values, non-overlapping rich-text titles, sheet-level
//! `FloatingNote` entries, object-typed `uiSettings.currentSheets`, and neutral deterministic
//! metadata with zero vendor branding or user PII) and round-tripping cleanly through CurveBook's
//! own `.prism` importer.

use std::collections::BTreeMap;

use curvebook_doc::{
    Cell, CellValue, ConstantValue, DataSetColumn, DataSheet, FloatingNote, InfoSheet, MultipleVariablesTable, ProjectDocument, SequenceProgression,
    SheetId, SubcolumnMode, TableArchetype, VariableRole, VariableSource, XColumnMode,
};
use curvebook_palette::Rgba8;
use serde_json::{Value, json};

use crate::archive::validate_project_document;
use crate::csv::{CsvOptions, format_cell_token, write_delimited_records};
use crate::error::{FormatError, ImportWarning, ImportWarningKind};
use crate::prism::schema::{FLOATING_NOTE_COLORS, elapsed_unit_seconds_factor, parse_strict_iso8601_date};
use crate::pzfx::{PzfxDroppedGroup, PzfxDroppedKind, PzfxExportPreflight};
use crate::zip::ZipWriter;

const SCHEMA_DOCUMENT: &str = "document.schema.json";
const SCHEMA_DATA_SHEET: &str = "sheets/data_sheet/data_sheet.schema.json";
const SCHEMA_DATA_TABLE: &str = "sheets/data_sheet/data_table/data_table.schema.json";
const SCHEMA_DATA_STORAGE: &str = "sheets/data_sheet/data_table/data_table_storage.schema.json";
const SCHEMA_DATA_SET: &str = "sheets/data_sheet/data_table/data_set.schema.json";
const SCHEMA_INFO_SHEET: &str = "sheets/info_sheet/info_sheet.schema.json";
const SCHEMA_FLOATING_NOTE: &str = "floating_note/floating_note.schema.json";
const DETERMINISTIC_TIMESTAMP: &str = "1970-01-01T00:00:00Z";
const MIN_FORMAT_APP_VERSION_KEY: &str = "minPrismVersion";

/// Legacy options struct retained for API compatibility with [`export_prism_bytes_with_options`].
///
/// Data-only `.prism` export is enabled by default for Beta; `experimental` is accepted as a
/// backwards-compatible no-op.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ArchiveExportOptions {
    /// Retained for backwards compatibility with pre-Beta callers; `.prism` export is un-gated.
    pub experimental: bool,
}

/// Result of exporting a CurveBook project to a data-only `.prism` container.
#[derive(Debug, Clone, PartialEq)]
pub struct ArchiveExportReport {
    pub bytes: Vec<u8>,
    pub preflight: PzfxExportPreflight,
    pub warnings: Vec<ImportWarning>,
}

/// Pure preflight audit computing every item dropped or flattened when exporting `doc` to `.prism`.
///
/// Shared verbatim by GUI confirmation modals and [`export_prism_bytes`] so preview counts and
/// sheet names never diverge from the final [`ArchiveExportReport`].
#[must_use]
pub fn preflight_archive_export(doc: &ProjectDocument) -> PzfxExportPreflight {
    let mut dropped = Vec::new();

    if !doc.result_sheets.is_empty() {
        let items: Vec<String> = doc.result_sheets.iter().map(|s| s.title().to_owned()).collect();
        let count = items.len();
        dropped.push(PzfxDroppedGroup {
            kind: PzfxDroppedKind::AnalysesAndResults,
            count,
            items,
            summary: format!(
                "dropped {count} analysis/result sheet(s) (`.prism` export stores data tables, info sheets, and data-sheet floating notes only)"
            ),
        });
    }
    if !doc.graph_sheets.is_empty() {
        let items: Vec<String> = doc.graph_sheets.iter().map(|s| s.title.clone()).collect();
        let count = items.len();
        dropped.push(PzfxDroppedGroup {
            kind: PzfxDroppedKind::Graphs,
            count,
            items,
            summary: format!("dropped {count} graph sheet(s) (`.prism` export is data-only; graph visuals require binary blobs)"),
        });
    }
    if !doc.layout_sheets.is_empty() {
        let items: Vec<String> = doc.layout_sheets.iter().map(|s| s.title.clone()).collect();
        let count = items.len();
        dropped.push(PzfxDroppedGroup {
            kind: PzfxDroppedKind::Layouts,
            count,
            items,
            summary: format!("dropped {count} layout sheet(s) (`.prism` export is data-only; layout geometry requires binary blobs)"),
        });
    }

    let mut link_count = 0_usize;
    let mut link_sheets = Vec::new();
    let mut formula_count = 0_usize;
    let mut formula_items = Vec::new();
    let mut unrep_items = Vec::new();

    for ds in &doc.data_sheets {
        if !ds.linked_regions.is_empty() {
            link_count = link_count.saturating_add(ds.linked_regions.len());
            link_sheets.push(ds.title.clone());
        }
        if let TableArchetype::MultipleVariables(mv) = &ds.archetype {
            for col in &mv.variables {
                if matches!(col.source, VariableSource::Calculated { .. }) {
                    formula_count = formula_count.saturating_add(1);
                    formula_items.push(format!("{}: {}", ds.title, col.title));
                }
            }
        }
        if let TableArchetype::Xy(xy) = &ds.archetype
            && let XColumnMode::DateOrElapsedTime { unit_label } = &xy.x_mode
            && requires_numeric_elapsed_x(xy, unit_label)
        {
            unrep_items.push(format!("{} (elapsed X values exported as numbers to preserve precision)", ds.title));
        }
        if !ds.exclusion_notes.is_empty() {
            unrep_items.push(format!("{} ({} exclusion note(s))", ds.title, ds.exclusion_notes.len()));
        }
        if !ds.plate_well_origins.is_empty() {
            unrep_items.push(format!("{} (plate well origin metadata)", ds.title));
        }
    }
    for info in &doc.info_sheets {
        for id in info.linked_data_sheets.iter().skip(1) {
            let title = doc.data_sheet(id).map_or_else(|| id.as_str(), |sheet| sheet.title.as_str());
            unrep_items.push(format!("{} (link to data sheet “{title}” omitted)", info.title));
        }
        if !info.floating_notes.is_empty() {
            unrep_items.push(format!("{} ({} info-sheet floating note(s))", info.title, info.floating_notes.len()));
        }
    }

    if link_count > 0 {
        dropped.push(PzfxDroppedGroup {
            kind: PzfxDroppedKind::LiveLinks,
            count: link_count,
            items: link_sheets,
            summary: format!("dropped {link_count} live linked region(s) (current cell values exported statically)"),
        });
    }
    if !doc.image_assets.is_empty() {
        let items: Vec<String> = doc.image_assets.iter().map(|a| a.asset_id.clone()).collect();
        let count = items.len();
        dropped.push(PzfxDroppedGroup { kind: PzfxDroppedKind::Images, count, items, summary: format!("dropped {count} embedded image asset(s)") });
    }
    if !doc.checkpoints.is_empty() {
        let items: Vec<String> = doc.checkpoints.iter().map(|cp| cp.name.clone()).collect();
        let count = items.len();
        dropped.push(PzfxDroppedGroup {
            kind: PzfxDroppedKind::Checkpoints,
            count,
            items,
            summary: format!("dropped {count} project checkpoint(s)"),
        });
    }
    if formula_count > 0 {
        dropped.push(PzfxDroppedGroup {
            kind: PzfxDroppedKind::FormulasWrittenAsValues,
            count: formula_count,
            items: formula_items,
            summary: format!("exported {formula_count} calculated-variable formula column(s) as their current evaluated values"),
        });
    }
    if !unrep_items.is_empty() {
        let count = unrep_items.len();
        dropped.push(PzfxDroppedGroup {
            kind: PzfxDroppedKind::UnrepresentableTableFeatures,
            count,
            items: unrep_items,
            summary: format!("{count} table/sheet feature(s) have no `.prism` equivalent and were materialized or omitted"),
        });
    }

    PzfxExportPreflight { dropped, data_sheet_count: doc.data_sheets.len(), info_sheet_count: doc.info_sheets.len() }
}

/// Export `doc` to a deterministic data-only `.prism` archive honoring [`ArchiveExportOptions`].
///
/// Kept for backwards compatibility with callers passing [`ArchiveExportOptions`]; delegates
/// directly to [`export_prism_bytes`].
pub fn export_prism_bytes_with_options(doc: &ProjectDocument, _options: ArchiveExportOptions) -> Result<ArchiveExportReport, FormatError> {
    export_prism_bytes(doc)
}

/// Backwards-compatible alias for [`export_prism_bytes`].
pub fn export_prism_bytes_experimental(doc: &ProjectDocument) -> Result<ArchiveExportReport, FormatError> {
    export_prism_bytes(doc)
}

#[derive(Debug, Default)]
struct ArchiveIdAlloc {
    next_uuid: u64,
    next_fen: u64,
}

impl ArchiveIdAlloc {
    fn next_uid(&mut self) -> String {
        self.next_uuid += 1;
        format!("A1000000-0000-4000-8000-{:012X}", self.next_uuid)
    }

    fn next_fen_id(&mut self) -> u64 {
        self.next_fen += 1;
        self.next_fen
    }
}

struct ExportCtx<'a> {
    writer: &'a mut ZipWriter,
    alloc: ArchiveIdAlloc,
    sheet_attrs: serde_json::Map<String, Value>,
    warnings: &'a mut Vec<ImportWarning>,
}

/// Export `doc` to a deterministic data-only `.prism` ID-indexed ZIP archive (§6.3).
pub fn export_prism_bytes(doc: &ProjectDocument) -> Result<ArchiveExportReport, FormatError> {
    validate_project_document(doc)?;

    let preflight = preflight_archive_export(doc);
    let mut warnings = Vec::new();
    push_preflight_warnings(doc, &preflight, &mut warnings);

    let mut writer = ZipWriter::new();
    let mut ctx = ExportCtx { writer: &mut writer, alloc: ArchiveIdAlloc::default(), sheet_attrs: serde_json::Map::new(), warnings: &mut warnings };

    let mut data_uids = Vec::with_capacity(doc.data_sheets.len());
    let mut info_uids = Vec::with_capacity(doc.info_sheets.len());
    let mut sheet_id_to_uid: BTreeMap<SheetId, String> = BTreeMap::new();
    let mut info_uid_set: BTreeMap<SheetId, String> = BTreeMap::new();

    if !doc.data_sheets.is_empty() {
        ctx.writer.add_dir("data/")?;
        ctx.writer.add_dir("data/sets/")?;
        ctx.writer.add_dir("data/sheets/")?;
        ctx.writer.add_dir("data/tables/")?;
    }
    for ds in &doc.data_sheets {
        let uid = ctx.alloc.next_uid();
        sheet_id_to_uid.insert(ds.id.clone(), uid.clone());
        data_uids.push(uid.clone());
        write_data_sheet_entries(&mut ctx, ds, &uid)?;
    }

    if !doc.info_sheets.is_empty() {
        ctx.writer.add_dir("info/")?;
    }
    for info in &doc.info_sheets {
        let uid = ctx.alloc.next_uid();
        sheet_id_to_uid.insert(info.id.clone(), uid.clone());
        info_uid_set.insert(info.id.clone(), uid.clone());
        info_uids.push(uid.clone());
        write_info_sheet_entry(&mut ctx, info, &uid, &sheet_id_to_uid)?;
    }

    let doc_json = build_document_json(doc, &data_uids, &info_uids, &sheet_id_to_uid, &info_uid_set, ctx.sheet_attrs);
    ctx.writer.add_file("document.json", serde_json::to_vec_pretty(&doc_json)?)?;

    let bytes = writer.finish()?;
    Ok(ArchiveExportReport { bytes, preflight, warnings })
}

fn push_preflight_warnings(doc: &ProjectDocument, preflight: &PzfxExportPreflight, warnings: &mut Vec<ImportWarning>) {
    if !doc.title.trim().is_empty() && doc.title != "Untitled Project" && doc.title != "Imported Project" {
        warnings.push(ImportWarning::new(
            ImportWarningKind::MissingMetadata,
            "document",
            format!("omitted project title `{}` during `.prism` export (external `.prism` derives title from filename)", doc.title),
        ));
    }
    for group in &preflight.dropped {
        let (kind, source) = match group.kind {
            PzfxDroppedKind::AnalysesAndResults => (ImportWarningKind::UnsupportedAnalysis, "analyses"),
            PzfxDroppedKind::Graphs => (ImportWarningKind::UnsupportedGraphOrLayout, "graphs"),
            PzfxDroppedKind::Layouts => (ImportWarningKind::UnsupportedGraphOrLayout, "layouts"),
            PzfxDroppedKind::LiveLinks => (ImportWarningKind::UnsupportedChunk, "live_links"),
            PzfxDroppedKind::Images => (ImportWarningKind::UnsupportedChunk, "images"),
            PzfxDroppedKind::Checkpoints => (ImportWarningKind::UnsupportedChunk, "checkpoints"),
            PzfxDroppedKind::FormulasWrittenAsValues => (ImportWarningKind::UnsupportedChunk, "formulas"),
            PzfxDroppedKind::UnrepresentableTableFeatures => (ImportWarningKind::UnsupportedChunk, "table_features"),
        };
        warnings.push(ImportWarning::new(kind, source, group.summary.clone()));
    }
}

fn build_document_json(
    doc: &ProjectDocument,
    data_uids: &[String],
    info_uids: &[String],
    sheet_id_to_uid: &BTreeMap<SheetId, String>,
    info_uid_set: &BTreeMap<SheetId, String>,
    sheet_attrs: serde_json::Map<String, Value>,
) -> Value {
    let mut sheets_obj = serde_json::Map::new();
    sheets_obj.insert(String::from("data"), json!(data_uids));
    if !info_uids.is_empty() {
        sheets_obj.insert(String::from("info"), json!(info_uids));
    }

    let active_is_info = doc.active_sheet_id.as_ref().is_some_and(|id| info_uid_set.contains_key(id));
    let current_sheet_type = if active_is_info || (data_uids.is_empty() && !info_uids.is_empty()) { "Info" } else { "Data" };
    let mut current_sheets = serde_json::Map::new();
    if let Some(active_id) = &doc.active_sheet_id
        && let Some(uid) = sheet_id_to_uid.get(active_id)
    {
        let folder = if active_is_info { "info" } else { "data" };
        current_sheets.insert(String::from(folder), Value::String(uid.clone()));
    }
    if !current_sheets.contains_key("data")
        && let Some(first_data) = data_uids.first()
    {
        current_sheets.insert(String::from("data"), Value::String(first_data.clone()));
    }
    if !current_sheets.contains_key("info")
        && let Some(first_info) = info_uids.first()
    {
        current_sheets.insert(String::from("info"), Value::String(first_info.clone()));
    }

    let creator = json!({
        "name": "CurveBook",
        "user": "",
        "version": env!("CARGO_PKG_VERSION"),
        "platform": "Win"
    });

    let mut root = serde_json::Map::new();
    root.insert(String::from("@class"), Value::String(String::from("Document")));
    root.insert(String::from("$id"), Value::String(String::from(SCHEMA_DOCUMENT)));
    root.insert(String::from("creationDate"), Value::String(String::from(DETERMINISTIC_TIMESTAMP)));
    root.insert(String::from("modificationDate"), Value::String(String::from(DETERMINISTIC_TIMESTAMP)));
    root.insert(String::from("createdBy"), creator.clone());
    root.insert(String::from("modifiedBy"), creator);
    root.insert(String::from("formatVersion"), Value::String(String::from("1-0-0")));
    root.insert(String::from("minFormatVersion"), Value::String(String::from("1-0-0")));
    root.insert(String::from(MIN_FORMAT_APP_VERSION_KEY), Value::String(String::from("10.0.0")));
    root.insert(String::from("sheets"), Value::Object(sheets_obj));
    root.insert(
        String::from("uiSettings"),
        json!({
            "currentSheetType": current_sheet_type,
            "viewMode": "sheet",
            "nextDataSheetNumber": doc.data_sheets.len() + 1,
            "printer": {
                "defaultPaperSize": { "width": 8.5, "height": 11.0 },
                "deviceName": "",
                "driverVersion": 0,
                "specVersion": 0,
                "driverExtra": 0
            },
            "navigator": {
                "width": 200,
                "collapsedFolders": {
                    "data": false,
                    "info": false,
                    "analyses": false,
                    "graphs": false,
                    "layouts": false,
                    "dataAndAnalyses": false,
                    "search": false,
                    "family": false
                }
            },
            "currentSheets": Value::Object(current_sheets)
        }),
    );
    root.insert(String::from("sheetAttributesMap"), Value::Object(sheet_attrs));
    Value::Object(root)
}

fn format_rgba_hex(c: Rgba8) -> String {
    format!("#{:02X}{:02X}{:02X}", c.r, c.g, c.b)
}

fn build_sheet_attr_obj(title: &str, color_tag: Option<Rgba8>, frozen: bool) -> Value {
    let mut map = serde_json::Map::new();
    map.insert(String::from("title"), Value::String(title.to_owned()));
    if let Some(c) = color_tag {
        map.insert(String::from("highlightColor"), Value::String(format_rgba_hex(c)));
    }
    if frozen {
        map.insert(String::from("isFrozen"), Value::Bool(true));
    }
    Value::Object(map)
}

#[derive(Debug, Clone, Copy)]
enum ExportSubcolTransform {
    Direct,
    /// CurveBook `MeanLowHigh` `[Mean, -Err, +Err]` -> `.prism` `y_plus_minus` `[Y, +Err, -Err]`.
    SwapMeanLowHigh,
    /// CurveBook `MeanCvN` `[Mean, %CV, N]` -> `.prism` `y_cv_n` `[Mean, SD, N]`.
    ConvertCvPercentToSd,
    /// CurveBook `[Center, Lower, Upper]` -> `.prism` `y_high_low` `[Center, Upper - Center, Center - Lower]`.
    ConvertLimitsToOffsets,
}

fn resolve_export_data_format(
    mode: SubcolumnMode,
    sheet_id: &str,
    warnings: &mut Vec<ImportWarning>,
) -> (&'static str, Option<usize>, ExportSubcolTransform) {
    match mode {
        SubcolumnMode::Single => ("y_single", None, ExportSubcolTransform::Direct),
        SubcolumnMode::RawReplicates(n) => ("y_replicates", Some(n), ExportSubcolTransform::Direct),
        SubcolumnMode::MeanSdN => ("y_sd_n", None, ExportSubcolTransform::Direct),
        SubcolumnMode::MeanSemN => ("y_se_n", None, ExportSubcolTransform::Direct),
        SubcolumnMode::MeanCvN => ("y_cv_n", None, ExportSubcolTransform::ConvertCvPercentToSd),
        SubcolumnMode::MeanSd => ("y_sd", None, ExportSubcolTransform::Direct),
        SubcolumnMode::MeanSem => ("y_se", None, ExportSubcolTransform::Direct),
        SubcolumnMode::MeanLowHigh => ("y_plus_minus", None, ExportSubcolTransform::SwapMeanLowHigh),
        SubcolumnMode::UpperLowerLimits | SubcolumnMode::MedianIqr => {
            warnings.push(ImportWarning::new(
                ImportWarningKind::CoercedValue,
                sheet_id,
                format!("subcolumn mode {mode:?} on `{sheet_id}` converted to `y_high_low` offsets for `.prism` export"),
            ));
            ("y_high_low", None, ExportSubcolTransform::ConvertLimitsToOffsets)
        }
    }
}

fn write_data_sheet_entries(ctx: &mut ExportCtx<'_>, ds: &DataSheet, sheet_uid: &str) -> Result<(), FormatError> {
    ctx.sheet_attrs.insert(sheet_uid.to_owned(), build_sheet_attr_obj(&ds.title, ds.color_tag, ds.frozen));

    let sheet_fen = ctx.alloc.next_fen_id();
    let table_uid = ctx.alloc.next_uid();
    let row_count = ds.archetype.row_count();
    let row_titles = extract_row_titles(&ds.archetype);
    let has_row_titles = row_titles.iter().any(|t| !t.trim().is_empty());
    let row_factor_title = match &ds.archetype {
        TableArchetype::Grouped(g) => g.row_factor_title.trim(),
        TableArchetype::Contingency(c) => c.row_factor_title.trim(),
        _ => "",
    };
    let rt_uid = if has_row_titles || !row_factor_title.is_empty() {
        let uid = ctx.alloc.next_uid();
        let fen = ctx.alloc.next_fen_id();
        let rt_json = json!({
            "@class": "DataSet",
            "$id": SCHEMA_DATA_SET,
            "uid": uid,
            "fenID": fen,
            "format": "text",
            "attributes": ["DS_ATTR_RT"],
            "title": encode_rich_text_value(row_factor_title),
            "replicates": [build_replicate_json("string", None, row_count, &[], &[])]
        });
        ctx.writer.add_file(&format!("data/sets/{uid}.json"), serde_json::to_vec_pretty(&rt_json)?)?;
        Some(uid)
    } else {
        None
    };

    let (table_format, table_class, data_format, reps_count, x_info, y_export_cols, subcol_titles_uid) = prepare_archetype_export(ctx, ds)?;

    // Build headerless CSV rows: [rowTitles?][X? (0 cols if series)][Y datasets...]
    let emit_rt_col = rt_uid.is_some();
    let mut csv_rows: Vec<Vec<String>> = vec![Vec::new(); row_count];
    let mut expected_cols = usize::from(emit_rt_col);
    if emit_rt_col {
        for (r, row) in csv_rows.iter_mut().enumerate() {
            row.push(row_titles.get(r).cloned().unwrap_or_default());
        }
    }
    if let Some(ref x) = x_info {
        expected_cols += x.csv_width;
        for (r, row) in csv_rows.iter_mut().enumerate() {
            if let Some(x_row) = x.csv_rows.get(r) {
                row.extend(x_row.iter().cloned());
            }
        }
    }
    for y_col in &y_export_cols {
        expected_cols += y_col.csv_width;
        for (r, row) in csv_rows.iter_mut().enumerate() {
            if let Some(y_row) = y_col.csv_rows.get(r) {
                row.extend(y_row.iter().cloned());
            }
        }
    }

    let ncols = csv_rows.first().map_or(expected_cols, Vec::len);
    let csv_opts = CsvOptions { header_rows: 0, parse_asterisk_exclusions: false, ..CsvOptions::csv() };
    let csv_text = write_delimited_records(&csv_rows, &csv_opts);

    ctx.writer.add_dir(&format!("data/tables/{table_uid}/"))?;
    ctx.writer.add_file(&format!("data/tables/{table_uid}/data.csv"), csv_text.into_bytes())?;

    let content_json = json!({
        "$id": SCHEMA_DATA_STORAGE,
        "numberOfColumns": ncols,
        "numberOfRows": row_count,
        "version": 1
    });
    ctx.writer.add_file(&format!("data/tables/{table_uid}/content.json"), serde_json::to_vec_pretty(&content_json)?)?;

    let y_uids: Vec<String> = y_export_cols.iter().map(|c| c.uid.clone()).collect();
    let mut table_obj = serde_json::Map::new();
    table_obj.insert(String::from("@class"), Value::String(table_class.to_owned()));
    table_obj.insert(String::from("$id"), Value::String(String::from(SCHEMA_DATA_TABLE)));
    table_obj.insert(String::from("uid"), Value::String(table_uid));
    table_obj.insert(String::from("format"), Value::String(table_format.to_owned()));
    table_obj.insert(String::from("dataFormat"), Value::String(data_format.to_owned()));
    table_obj.insert(String::from("dataSets"), json!(y_uids));
    if let Some(rc) = reps_count {
        table_obj.insert(String::from("replicatesCount"), json!(rc));
    }
    if let Some(uid) = rt_uid {
        table_obj.insert(String::from("rowTitlesDataSet"), Value::String(uid));
    }
    if let Some(ref x) = x_info {
        table_obj.insert(String::from("xDataSet"), Value::String(x.uid.clone()));
        table_obj.insert(String::from("xDataSetFormat"), Value::String(x.format.to_owned()));
    }
    if let Some(ref st_uid) = subcol_titles_uid {
        table_obj.insert(String::from("subcolumnTitlesDataSet"), Value::String(st_uid.clone()));
    }

    let mut sheet_obj = serde_json::Map::new();
    sheet_obj.insert(String::from("@class"), Value::String(String::from("DataSheet")));
    sheet_obj.insert(String::from("$id"), Value::String(String::from(SCHEMA_DATA_SHEET)));
    sheet_obj.insert(String::from("uid"), Value::String(sheet_uid.to_owned()));
    sheet_obj.insert(String::from("fenID"), json!(sheet_fen));
    sheet_obj.insert(String::from("title"), Value::String(ds.title.clone()));
    if let Some(c) = ds.color_tag {
        sheet_obj.insert(String::from("highlightColor"), Value::String(format_rgba_hex(c)));
    }
    let hide_row_titles = match &ds.archetype {
        TableArchetype::Xy(t) => !has_row_titles && !t.row_titles_expanded,
        TableArchetype::Column(t) => !has_row_titles && !t.row_titles_expanded,
        TableArchetype::Survival(t) => !has_row_titles && !t.row_titles_expanded,
        TableArchetype::MultipleVariables(t) => !has_row_titles && !t.row_titles_expanded,
        TableArchetype::Nested(t) => !has_row_titles && !t.row_titles_expanded,
        TableArchetype::Grouped(_) | TableArchetype::Contingency(_) | TableArchetype::PartsOfWhole(_) => false,
    };
    let mut sheet_flags: Vec<&'static str> = Vec::new();
    if hide_row_titles {
        sheet_flags.push("HIDE_ROW_TITLES");
    }
    if subcol_titles_uid.is_some() {
        sheet_flags.push("DATASETS_USES_OWN_TITLES");
    }
    if !sheet_flags.is_empty() {
        sheet_obj.insert(String::from("flags"), json!(sheet_flags));
    }
    sheet_obj.insert(String::from("table"), Value::Object(table_obj));
    sheet_obj.insert(String::from("font"), json!({ "family": "Arial", "size": 10.0 }));
    sheet_obj.insert(String::from("titleWidth"), json!(70));
    sheet_obj.insert(String::from("xSubColWidth"), json!(70));
    sheet_obj.insert(String::from("maxDataSets"), json!(y_export_cols.len()));
    sheet_obj.insert(String::from("maxRow"), json!(row_count));
    sheet_obj.insert(
        String::from("selectionRange"),
        json!({
            "startCell": { "row": 0, "column": 0, "subcolumn": 0 },
            "endCell": { "row": 0, "column": 0, "subcolumn": 0 }
        }),
    );
    sheet_obj.insert(String::from("anchorRow"), json!(0));
    sheet_obj.insert(String::from("anchorColumn"), json!(0));
    sheet_obj.insert(String::from("firstSubColumn"), json!(0));
    sheet_obj.insert(String::from("xRowWidth"), json!(70));
    sheet_obj.insert(String::from("rowTitlesWidth"), json!(70));
    let dt_units = match &ds.archetype {
        TableArchetype::Xy(xy) => match &xy.x_mode {
            XColumnMode::DateOrElapsedTime { unit_label } if !unit_label.trim().is_empty() => normalize_datetime_unit(unit_label),
            _ => "Minutes",
        },
        _ => "Minutes",
    };
    sheet_obj.insert(String::from("subColumnTitleType"), Value::String(String::from("default")));
    sheet_obj.insert(String::from("dateTimeConversion"), json!({ "units": dt_units, "flags": ["ZERO_DATE", "AUTO_UNITS"] }));

    ctx.writer.add_dir(&format!("data/sheets/{sheet_uid}/"))?;
    let note_uids = write_data_sheet_floating_notes(ctx, &ds.floating_notes, sheet_uid)?;
    if !note_uids.is_empty() {
        sheet_obj.insert(String::from("floatingNotes"), json!(note_uids));
    }
    ctx.writer.add_file(&format!("data/sheets/{sheet_uid}/sheet.json"), serde_json::to_vec_pretty(&Value::Object(sheet_obj))?)?;
    Ok(())
}

struct ExportedXColumn {
    uid: String,
    format: &'static str,
    csv_width: usize,
    csv_rows: Vec<Vec<String>>,
}

struct ExportedYColumn {
    uid: String,
    csv_width: usize,
    csv_rows: Vec<Vec<String>>,
}

type PreparedArchetype = (&'static str, &'static str, &'static str, Option<usize>, Option<ExportedXColumn>, Vec<ExportedYColumn>, Option<String>);

fn prepare_archetype_export(ctx: &mut ExportCtx<'_>, ds: &DataSheet) -> Result<PreparedArchetype, FormatError> {
    let csv_opts = CsvOptions { header_rows: 0, parse_asterisk_exclusions: false, ..CsvOptions::csv() };
    let sheet_id = ds.id.as_str();
    match &ds.archetype {
        TableArchetype::Xy(xy) => {
            let (data_fmt, reps_cnt, xform) = resolve_export_data_format(xy.y_subcolumn_mode, sheet_id, ctx.warnings);
            let x_col = write_xy_x_dataset(ctx, xy, sheet_id, &csv_opts)?;
            let y_cols = write_dataset_columns_json(ctx, &xy.data_sets, data_fmt, xform, &csv_opts, sheet_id)?;
            let st_uid = write_subcol_titles_if_any(ctx, &xy.data_sets)?;
            Ok(("xy", "XYDataTable", data_fmt, reps_cnt, Some(x_col), y_cols, st_uid))
        }
        TableArchetype::Column(col) => {
            let (data_fmt, reps_cnt, xform) = resolve_export_data_format(col.subcolumn_mode, sheet_id, ctx.warnings);
            let y_cols = write_dataset_columns_json(ctx, &col.data_sets, data_fmt, xform, &csv_opts, sheet_id)?;
            let st_uid = write_subcol_titles_if_any(ctx, &col.data_sets)?;
            Ok(("column", "DataTable", data_fmt, reps_cnt, None, y_cols, st_uid))
        }
        TableArchetype::Grouped(grp) => {
            let (data_fmt, reps_cnt, xform) = resolve_export_data_format(grp.subcolumn_mode, sheet_id, ctx.warnings);
            let y_cols = write_dataset_columns_json(ctx, &grp.data_sets, data_fmt, xform, &csv_opts, sheet_id)?;
            let st_uid = write_subcol_titles_if_any(ctx, &grp.data_sets)?;
            Ok(("grouped", "DataTable", data_fmt, reps_cnt, None, y_cols, st_uid))
        }
        TableArchetype::Contingency(cont) => {
            let y_cols = write_dataset_columns_json(ctx, &cont.data_sets, "y_single", ExportSubcolTransform::Direct, &csv_opts, sheet_id)?;
            Ok(("contingency", "DataTable", "y_single", None, None, y_cols, None))
        }
        TableArchetype::Survival(surv) => {
            let x_uid = ctx.alloc.next_uid();
            let x_fen = ctx.alloc.next_fen_id();
            let x_excl = collect_excluded_rows(surv.times.iter());
            let x_rows: Vec<Vec<String>> = surv.times.iter().map(|c| vec![format_cell_value_unmasked(c, &csv_opts)]).collect();
            let x_decimals = resolve_replicate_decimals(None, &x_rows, 0);
            let x_json = json!({
                "@class": "DataSet",
                "$id": SCHEMA_DATA_SET,
                "uid": x_uid,
                "fenID": x_fen,
                "format": "y_single",
                "attributes": ["DS_ATTR_X"],
                "title": encode_rich_text_value(&surv.time_title),
                "replicates": [build_replicate_json("real", x_decimals, surv.times.len(), &x_excl, &[])]
            });
            ctx.writer.add_file(&format!("data/sets/{x_uid}.json"), serde_json::to_vec_pretty(&x_json)?)?;
            let x_col = ExportedXColumn { uid: x_uid, format: "y_single", csv_width: 1, csv_rows: x_rows };
            let y_cols = write_dataset_columns_json(ctx, &surv.cohorts, "y_single", ExportSubcolTransform::Direct, &csv_opts, sheet_id)?;
            Ok(("survival", "XYDataTable", "y_single", None, Some(x_col), y_cols, None))
        }
        TableArchetype::PartsOfWhole(pow) => {
            let y_cols = write_dataset_columns_json(ctx, &pow.data_sets, "y_single", ExportSubcolTransform::Direct, &csv_opts, sheet_id)?;
            Ok(("parts_of_whole", "DataTable", "y_single", None, None, y_cols, None))
        }
        TableArchetype::MultipleVariables(mv) => {
            let y_cols = write_multivariable_columns_json(ctx, mv, &csv_opts)?;
            Ok(("multivariable", "DataTable", "y_single", None, None, y_cols, None))
        }
        TableArchetype::Nested(nested) => {
            let units = nested.groups.iter().map(curvebook_doc::NestedGroupColumn::biological_unit_count).max().unwrap_or(1).max(1);
            let mut y_cols = Vec::with_capacity(nested.groups.len());
            let mut st_entries = Vec::new();
            for (g_idx, grp) in nested.groups.iter().enumerate() {
                let uid = ctx.alloc.next_uid();
                let fen = ctx.alloc.next_fen_id();
                let csv_rows: Vec<Vec<String>> = grp
                    .cells
                    .iter()
                    .map(|row| (0..units).map(|s| row.get(s).map_or_else(String::new, |c| format_cell_value_unmasked(c, &csv_opts))).collect())
                    .collect();
                let mut reps_json = Vec::with_capacity(units);
                for s in 0..units {
                    let excl: Vec<usize> =
                        grp.cells.iter().enumerate().filter_map(|(r, row)| row.get(s).is_some_and(|c| c.excluded).then_some(r)).collect();
                    let dec = resolve_replicate_decimals(None, &csv_rows, s);
                    reps_json.push(build_replicate_json("real", dec, grp.cells.len(), &excl, &[]));
                }
                let ds_json = json!({
                    "@class": "DataSet",
                    "$id": SCHEMA_DATA_SET,
                    "uid": uid,
                    "fenID": fen,
                    "format": "y_replicates",
                    "attributes": ["DS_ATTR_Y"],
                    "title": encode_rich_text_value(&grp.title),
                    "replicates": reps_json
                });
                ctx.writer.add_file(&format!("data/sets/{uid}.json"), serde_json::to_vec_pretty(&ds_json)?)?;
                y_cols.push(ExportedYColumn { uid, csv_width: units, csv_rows });

                let rep_titles: Vec<Value> = grp
                    .subcolumn_titles
                    .iter()
                    .take(units)
                    .enumerate()
                    .map(|(s, name)| json!({ "replicate": s, "name": encode_rich_text_value(name) }))
                    .collect();
                st_entries.push(json!({ "column": g_idx, "replicates": rep_titles }));
            }
            let st_uid = if st_entries.is_empty() {
                None
            } else {
                let uid = ctx.alloc.next_uid();
                let fen = ctx.alloc.next_fen_id();
                let st_json = json!({
                    "@class": "SubColumnTitlesDataSet",
                    "$id": SCHEMA_DATA_SET,
                    "uid": uid,
                    "fenID": fen,
                    "format": "text_replicates",
                    "replicate count": units,
                    "titles": st_entries
                });
                ctx.writer.add_file(&format!("data/sets/{uid}.json"), serde_json::to_vec_pretty(&st_json)?)?;
                Some(uid)
            };
            Ok(("nested", "DataTable", "y_replicates", Some(units), None, y_cols, st_uid))
        }
    }
}

fn write_multivariable_columns_json(
    ctx: &mut ExportCtx<'_>,
    mv: &MultipleVariablesTable,
    csv_opts: &CsvOptions,
) -> Result<Vec<ExportedYColumn>, FormatError> {
    let mut y_cols = Vec::with_capacity(mv.variables.len());
    for var in &mv.variables {
        let uid = ctx.alloc.next_uid();
        let fen = ctx.alloc.next_fen_id();
        let csv_rows: Vec<Vec<String>> = var.cells.iter().map(|c| vec![format_cell_value_unmasked(c, csv_opts)]).collect();
        let has_text = var.cells.iter().any(|c| matches!(c.value, CellValue::Text(_)));
        let current_type = match var.role {
            VariableRole::Label => "label",
            VariableRole::Categorical => "categorical",
            VariableRole::Continuous | VariableRole::Calculated => {
                if has_text {
                    "categorical"
                } else {
                    "continuous"
                }
            }
        };
        let dec = if current_type == "continuous" { resolve_replicate_decimals(var.display_decimals, &csv_rows, 0) } else { None };
        let rep = build_variable_replicate_json(&var.cells, dec);

        let mut ds_map = serde_json::Map::new();
        ds_map.insert(String::from("@class"), Value::String(String::from("VariableDataSet")));
        ds_map.insert(String::from("$id"), Value::String(String::from(SCHEMA_DATA_SET)));
        ds_map.insert(String::from("uid"), Value::String(uid.clone()));
        ds_map.insert(String::from("fenID"), json!(fen));
        ds_map.insert(String::from("format"), Value::String(String::from("y_single")));
        ds_map.insert(String::from("flags"), json!([]));
        ds_map.insert(String::from("attributes"), json!(["DS_ATTR_Y"]));
        ds_map.insert(String::from("title"), encode_rich_text_value(&var.title));
        ds_map.insert(String::from("replicates"), Value::Array(vec![rep]));
        ds_map.insert(String::from("currentType"), Value::String(current_type.to_owned()));
        ds_map.insert(String::from("isManual"), Value::Bool(true));

        let texts_count = var.cells.iter().filter(|c| matches!(c.value, CellValue::Text(_))).count();
        let ints_count = var.cells.iter().filter(|c| c.value.finite_f64().is_some_and(|v| v.fract() == 0.0)).count();
        if texts_count > 0 {
            ds_map.insert(String::from("textsCount"), json!(texts_count));
        }
        if ints_count > 0 {
            ds_map.insert(String::from("integersCount"), json!(ints_count));
        }
        if current_type == "categorical" {
            let categories = build_variable_categories(&var.cells, &csv_rows);
            if !categories.is_empty() {
                ds_map.insert(String::from("categories"), Value::Array(categories));
            }
        }

        ctx.writer.add_file(&format!("data/sets/{uid}.json"), serde_json::to_vec_pretty(&Value::Object(ds_map))?)?;
        y_cols.push(ExportedYColumn { uid, csv_width: 1, csv_rows });
    }
    Ok(y_cols)
}

fn build_variable_replicate_json(cells: &[Cell], decimals: Option<u8>) -> Value {
    let mut map = serde_json::Map::new();
    map.insert(String::from("@class"), Value::String(String::from("DriverReplicate")));
    map.insert(String::from("valueType"), Value::String(String::from("real")));
    map.insert(String::from("commonAttributes"), json!(["NUMERIC"]));
    map.insert(String::from("significantDigitsCount"), json!(7));
    if let Some(d) = decimals {
        map.insert(String::from("decimalsLength"), json!(d));
    }
    if !cells.is_empty() {
        map.insert(String::from("firstRow"), json!(0));
        map.insert(String::from("lastRow"), json!(cells.len() - 1));
    }

    let mut text_plain = Vec::new();
    let mut text_excl = Vec::new();
    let mut num_excl = Vec::new();
    for (r, cell) in cells.iter().enumerate() {
        match (&cell.value, cell.excluded) {
            (CellValue::Text(_), false) => text_plain.push(r),
            (CellValue::Text(_), true) => text_excl.push(r),
            (_, true) => num_excl.push(r),
            (_, false) => {}
        }
    }
    let mut cell_attrs = Vec::new();
    if !text_plain.is_empty() {
        cell_attrs.push(json!({ "rows": format_row_ranges(&text_plain), "attributes": [] }));
    }
    if !text_excl.is_empty() {
        cell_attrs.push(json!({ "rows": format_row_ranges(&text_excl), "attributes": ["EXCLUDED"] }));
    }
    if !num_excl.is_empty() {
        cell_attrs.push(json!({ "rows": format_row_ranges(&num_excl), "attributes": ["NUMERIC", "EXCLUDED"] }));
    }
    if !cell_attrs.is_empty() {
        map.insert(String::from("cellAttributes"), Value::Array(cell_attrs));
    }
    Value::Object(map)
}

fn build_variable_categories(cells: &[Cell], csv_rows: &[Vec<String>]) -> Vec<Value> {
    let mut order: Vec<String> = Vec::new();
    let mut stats: BTreeMap<String, (usize, usize, usize)> = BTreeMap::new();
    for (r, (cell, row)) in cells.iter().zip(csv_rows.iter()).enumerate() {
        let name = row.first().map_or("", String::as_str).trim();
        if name.is_empty() {
            continue;
        }
        let entry = stats.entry(name.to_owned()).or_insert_with(|| {
            order.push(name.to_owned());
            (r, 0, 0)
        });
        entry.1 += 1;
        if cell.excluded {
            entry.2 += 1;
        }
    }
    order
        .into_iter()
        .enumerate()
        .filter_map(|(id, name)| {
            let (first_row, usage, excl) = stats.get(&name).copied()?;
            Some(json!({
                "id": id,
                "firstRowIndex": first_row,
                "usageCount": usage,
                "excludesCount": excl,
                "name": name
            }))
        })
        .collect()
}

fn write_xy_x_dataset(
    ctx: &mut ExportCtx<'_>,
    xy: &curvebook_doc::XyTable,
    sheet_id: &str,
    csv_opts: &CsvOptions,
) -> Result<ExportedXColumn, FormatError> {
    let uid = ctx.alloc.next_uid();
    let fen = ctx.alloc.next_fen_id();
    let row_count = xy.row_count();
    match &xy.x_mode {
        XColumnMode::GeneratedSequence { start, step, progression: SequenceProgression::Arithmetic } => {
            let mut rep = serde_json::Map::new();
            rep.insert(String::from("@class"), Value::String(String::from("SeriesReplicate")));
            rep.insert(String::from("valueType"), Value::String(String::from("real")));
            rep.insert(String::from("commonAttributes"), json!(["NUMERIC", "NOEDIT", "NOTCONV"]));
            let start_s = format_cell_token(&Cell::number(*start), csv_opts);
            let step_s = format_cell_token(&Cell::number(*step), csv_opts);
            let series_dec = match xy.x_display_decimals {
                Some(0) => None,
                Some(d) => Some(d.min(15)),
                None => infer_decimals_from_tokens([start_s.as_str(), step_s.as_str()].into_iter()),
            };
            if let Some(d) = series_dec {
                rep.insert(String::from("decimalsLength"), json!(d));
            }
            rep.insert(String::from("significantDigitsCount"), json!(7));
            rep.insert(String::from("startValue"), json!(start));
            rep.insert(String::from("interval"), json!(step));
            let x_json = json!({
                "@class": "DataSet",
                "$id": SCHEMA_DATA_SET,
                "uid": uid,
                "fenID": fen,
                "format": "series",
                "attributes": ["DS_ATTR_X"],
                "title": encode_rich_text_value(&xy.x_title),
                "replicates": [Value::Object(rep)]
            });
            ctx.writer.add_file(&format!("data/sets/{uid}.json"), serde_json::to_vec_pretty(&x_json)?)?;
            // Series X occupies 0 columns in `data.csv`!
            Ok(ExportedXColumn { uid, format: "series", csv_width: 0, csv_rows: vec![Vec::new(); row_count] })
        }
        XColumnMode::GeneratedSequence { progression: SequenceProgression::Geometric, .. } => {
            ctx.warnings.push(ImportWarning::new(
                ImportWarningKind::CoercedValue,
                sheet_id,
                format!("geometric X sequence on `{sheet_id}` materialized as explicit numeric X values in `.prism` export"),
            ));
            let csv_rows: Vec<Vec<String>> =
                (0..row_count).map(|r| vec![format_cell_value_unmasked(&xy.materialized_x_cell_at(r), csv_opts)]).collect();
            let dec = resolve_replicate_decimals(xy.x_display_decimals, &csv_rows, 0);
            let x_json = json!({
                "@class": "DataSet",
                "$id": SCHEMA_DATA_SET,
                "uid": uid,
                "fenID": fen,
                "format": "y_single",
                "attributes": ["DS_ATTR_X"],
                "title": encode_rich_text_value(&xy.x_title),
                "replicates": [build_replicate_json("real", dec, row_count, &[], &[])]
            });
            ctx.writer.add_file(&format!("data/sets/{uid}.json"), serde_json::to_vec_pretty(&x_json)?)?;
            Ok(ExportedXColumn { uid, format: "y_single", csv_width: 1, csv_rows })
        }
        XColumnMode::DateOrElapsedTime { unit_label } if !requires_numeric_elapsed_x(xy, unit_label) => {
            let norm_units = normalize_datetime_unit(unit_label);
            let milliseconds_per_unit = elapsed_unit_seconds_factor(unit_label) * 1_000.0;
            let excl = collect_excluded_rows(xy.x_cells.iter().filter_map(|r| r.first()));
            let csv_rows: Vec<Vec<String>> = xy
                .x_cells
                .iter()
                .map(|r| {
                    let token = match r.first() {
                        None => String::new(),
                        Some(cell) => cell
                            .value
                            .finite_f64()
                            .and_then(|v| elapsed_milliseconds(v, milliseconds_per_unit).map(|ms| format_elapsed_hms(ms, v < 0.0)))
                            .unwrap_or_else(|| format_cell_value_unmasked(cell, csv_opts)),
                    };
                    vec![token]
                })
                .collect();
            let x_json = json!({
                "@class": "DataSet",
                "$id": SCHEMA_DATA_SET,
                "uid": uid,
                "fenID": fen,
                "format": "timeSpan",
                "attributes": ["DS_ATTR_X"],
                "title": encode_rich_text_value(&xy.x_title),
                "dateTimeConversion": { "units": norm_units, "flags": ["ZERO_DATE", "AUTO_UNITS"] },
                "replicates": [build_replicate_json("timespan", xy.x_display_decimals.filter(|&d| d > 0), row_count, &excl, &[])]
            });
            ctx.writer.add_file(&format!("data/sets/{uid}.json"), serde_json::to_vec_pretty(&x_json)?)?;
            Ok(ExportedXColumn { uid, format: "timeSpan", csv_width: 1, csv_rows })
        }
        XColumnMode::Numbers { .. } | XColumnMode::DateOrElapsedTime { .. } => {
            let x_subs = xy.x_mode.subcolumn_count();
            let (fmt, emit_subs) = if x_subs >= 2 { ("y_errorBar", 2) } else { ("y_single", 1) };
            let title = if let XColumnMode::DateOrElapsedTime { unit_label } = &xy.x_mode {
                ctx.warnings.push(ImportWarning::new(
                    ImportWarningKind::CoercedValue,
                    sheet_id,
                    "elapsed X column exported as numeric values because its coordinates cannot be represented at millisecond precision",
                ));
                let unit = unit_label.trim();
                if unit.is_empty() { encode_rich_text_value(&xy.x_title) } else { encode_rich_text_value(&format!("{} ({unit})", xy.x_title)) }
            } else {
                if x_subs > 2
                    && let XColumnMode::Numbers { subcolumn_mode } = xy.x_mode
                {
                    ctx.warnings.push(ImportWarning::new(
                        ImportWarningKind::CoercedValue,
                        sheet_id,
                        format!("X subcolumn mode {subcolumn_mode:?} truncated to 2 subcolumns (`y_errorBar`) in `.prism` export"),
                    ));
                }
                encode_rich_text_value(&xy.x_title)
            };
            let csv_rows: Vec<Vec<String>> = xy
                .x_cells
                .iter()
                .map(|row| (0..emit_subs).map(|s| row.get(s).map_or_else(String::new, |c| format_cell_value_unmasked(c, csv_opts))).collect())
                .collect();
            // External `.prism` readers apply `replicates[0].decimalsLength` to both X and
            // Err. Bar on `DS_ATTR_X` `y_errorBar` datasets, so share the max across both
            // subcolumns to avoid rounding finer error-bar values on display.
            let shared_dec = (0..emit_subs).filter_map(|s| resolve_replicate_decimals(xy.x_display_decimals, &csv_rows, s)).max();
            let mut reps = Vec::with_capacity(emit_subs);
            for s in 0..emit_subs {
                let excl: Vec<usize> =
                    xy.x_cells.iter().enumerate().filter_map(|(r, row)| row.get(s).is_some_and(|c| c.excluded).then_some(r)).collect();
                reps.push(build_replicate_json("real", shared_dec, row_count, &excl, &[]));
            }
            let x_json = json!({
                "@class": "DataSet",
                "$id": SCHEMA_DATA_SET,
                "uid": uid,
                "fenID": fen,
                "format": fmt,
                "attributes": ["DS_ATTR_X"],
                "title": title,
                "replicates": reps
            });
            ctx.writer.add_file(&format!("data/sets/{uid}.json"), serde_json::to_vec_pretty(&x_json)?)?;
            Ok(ExportedXColumn { uid, format: fmt, csv_width: emit_subs, csv_rows })
        }
    }
}

fn write_dataset_columns_json(
    ctx: &mut ExportCtx<'_>,
    columns: &[DataSetColumn],
    data_format: &str,
    transform: ExportSubcolTransform,
    csv_opts: &CsvOptions,
    sheet_id: &str,
) -> Result<Vec<ExportedYColumn>, FormatError> {
    let mut out = Vec::with_capacity(columns.len());
    let has_integer_n_subcol = matches!(data_format, "y_sd_n" | "y_se_n" | "y_cv_n");
    for col in columns {
        let uid = ctx.alloc.next_uid();
        let fen = ctx.alloc.next_fen_id();
        let subs = col.subcolumn_count().max(1);

        let mut csv_rows = Vec::with_capacity(col.cells.len());
        let mut warned_zero_cv = false;
        for row in &col.cells {
            let formatted = format_y_row(row, subs, transform, csv_opts, &mut warned_zero_cv);
            csv_rows.push(formatted);
        }
        if warned_zero_cv {
            ctx.warnings.push(ImportWarning::new(
                ImportWarningKind::CoercedValue,
                sheet_id,
                format!("MeanCvN row with Mean = 0 on `{sheet_id}` converted to SD = 0 in `.prism` `y_cv_n` export"),
            ));
        }

        let mut reps_json = Vec::with_capacity(subs);
        for s in 0..subs {
            let source_sub = match transform {
                ExportSubcolTransform::SwapMeanLowHigh | ExportSubcolTransform::ConvertLimitsToOffsets if s == 1 => 2,
                ExportSubcolTransform::SwapMeanLowHigh | ExportSubcolTransform::ConvertLimitsToOffsets if s == 2 => 1,
                _ => s,
            };
            let excl: Vec<usize> =
                col.cells.iter().enumerate().filter_map(|(r, row)| row.get(source_sub).is_some_and(|c| c.excluded).then_some(r)).collect();
            let is_int_n = has_integer_n_subcol && s == 2;
            let value_type = if is_int_n { "int" } else { "real" };
            let dec = if is_int_n { None } else { resolve_replicate_decimals(col.display_decimals, &csv_rows, s) };
            reps_json.push(build_replicate_json(value_type, dec, col.cells.len(), &excl, &[]));
        }
        let ds_json = json!({
            "@class": "DataSet",
            "$id": SCHEMA_DATA_SET,
            "uid": uid,
            "fenID": fen,
            "format": data_format,
            "attributes": ["DS_ATTR_Y"],
            "title": encode_rich_text_value(&col.title),
            "replicates": reps_json
        });
        ctx.writer.add_file(&format!("data/sets/{uid}.json"), serde_json::to_vec_pretty(&ds_json)?)?;
        out.push(ExportedYColumn { uid, csv_width: subs, csv_rows });
    }
    Ok(out)
}

fn format_y_row(row: &[Cell], subs: usize, transform: ExportSubcolTransform, csv_opts: &CsvOptions, warned_zero_cv: &mut bool) -> Vec<String> {
    match transform {
        ExportSubcolTransform::Direct => {
            (0..subs).map(|s| row.get(s).map_or_else(String::new, |c| format_cell_value_unmasked(c, csv_opts))).collect()
        }
        ExportSubcolTransform::SwapMeanLowHigh => {
            // CurveBook `[0: Mean, 1: -Err, 2: +Err]` -> `.prism` `[0: Y, 1: +Err, 2: -Err]`
            let c0 = row.first().map_or_else(String::new, |c| format_cell_value_unmasked(c, csv_opts));
            let c_plus = row.get(2).map_or_else(String::new, |c| format_cell_value_unmasked(c, csv_opts));
            let c_minus = row.get(1).map_or_else(String::new, |c| format_cell_value_unmasked(c, csv_opts));
            vec![c0, c_plus, c_minus]
        }
        ExportSubcolTransform::ConvertCvPercentToSd => {
            let mean_opt = row.first().and_then(|c| c.value.finite_f64());
            let cv_opt = row.get(1).and_then(|c| c.value.finite_f64());
            let c0 = row.first().map_or_else(String::new, |c| format_cell_value_unmasked(c, csv_opts));
            let c1 = match (mean_opt, cv_opt) {
                (Some(m), Some(cv)) => {
                    if m == 0.0 && cv > 0.0 {
                        *warned_zero_cv = true;
                    }
                    let sd = m.abs() * cv / 100.0;
                    format_cell_token(&Cell::number(sd), csv_opts)
                }
                _ => row.get(1).map_or_else(String::new, |c| format_cell_value_unmasked(c, csv_opts)),
            };
            let c2 = row.get(2).map_or_else(String::new, |c| format_cell_value_unmasked(c, csv_opts));
            vec![c0, c1, c2]
        }
        ExportSubcolTransform::ConvertLimitsToOffsets => {
            let center = row.first().and_then(|c| c.value.finite_f64());
            let lower = row.get(1).and_then(|c| c.value.finite_f64());
            let upper = row.get(2).and_then(|c| c.value.finite_f64());
            let c0 = row.first().map_or_else(String::new, |c| format_cell_value_unmasked(c, csv_opts));
            let c_plus = match (center, upper) {
                (Some(m), Some(u)) => format_cell_token(&Cell::number((u - m).max(0.0)), csv_opts),
                _ => String::new(),
            };
            let c_minus = match (center, lower) {
                (Some(m), Some(l)) => format_cell_token(&Cell::number((m - l).max(0.0)), csv_opts),
                _ => String::new(),
            };
            vec![c0, c_plus, c_minus]
        }
    }
}

fn write_subcol_titles_if_any(ctx: &mut ExportCtx<'_>, columns: &[DataSetColumn]) -> Result<Option<String>, FormatError> {
    let mut entries = Vec::new();
    let mut max_subs = 0_usize;
    for (c_idx, col) in columns.iter().enumerate() {
        if col.subcolumn_titles.iter().any(|t| !t.trim().is_empty()) {
            max_subs = max_subs.max(col.subcolumn_titles.len());
            let reps: Vec<Value> =
                col.subcolumn_titles.iter().enumerate().map(|(s, name)| json!({ "replicate": s, "name": encode_rich_text_value(name) })).collect();
            entries.push(json!({ "column": c_idx, "replicates": reps }));
        }
    }
    if entries.is_empty() {
        return Ok(None);
    }
    let uid = ctx.alloc.next_uid();
    let fen = ctx.alloc.next_fen_id();
    let st_json = json!({
        "@class": "SubColumnTitlesDataSet",
        "$id": SCHEMA_DATA_SET,
        "uid": uid,
        "fenID": fen,
        "format": "text_replicates",
        "replicate count": max_subs,
        "titles": entries
    });
    ctx.writer.add_file(&format!("data/sets/{uid}.json"), serde_json::to_vec_pretty(&st_json)?)?;
    Ok(Some(uid))
}

fn write_info_sheet_entry(
    ctx: &mut ExportCtx<'_>,
    info: &InfoSheet,
    info_uid: &str,
    sheet_id_to_uid: &BTreeMap<SheetId, String>,
) -> Result<(), FormatError> {
    if !info.floating_notes.is_empty() {
        ctx.warnings.push(ImportWarning::new(
            ImportWarningKind::IgnoredSection,
            info.id.as_str(),
            format!("dropped {} floating note(s) on info sheet `{}`", info.floating_notes.len(), info.title),
        ));
    }
    ctx.sheet_attrs.insert(info_uid.to_owned(), build_sheet_attr_obj(&info.title, info.color_tag, false));
    let fen = ctx.alloc.next_fen_id();

    if info.linked_data_sheets.len() > 1 {
        ctx.warnings.push(ImportWarning::new(
            ImportWarningKind::MissingMetadata,
            info.id.as_str(),
            format!(
                "info sheet `{}` links {} data sheets; `.prism` export preserves only the first (`linkedDataSheetID`)",
                info.title,
                info.linked_data_sheets.len()
            ),
        ));
    }

    let mut experiment_date = String::new();
    let mut constants_arr = Vec::new();
    for c in &info.constants {
        if c.name.eq_ignore_ascii_case("Experiment Date")
            && let ConstantValue::Date(ref d) = c.value
        {
            experiment_date = d.clone();
            continue;
        }
        if let Some(ref units) = c.units
            && !units.trim().is_empty()
        {
            ctx.warnings.push(ImportWarning::new(
                ImportWarningKind::MissingMetadata,
                info.id.as_str(),
                format!("dropped units `{units}` on info constant `{}` during `.prism` export", c.name),
            ));
        }
        if let ConstantValue::Text(ref raw) = c.value {
            let trimmed = raw.trim();
            let would_coerce = trimmed.parse::<f64>().is_ok_and(f64::is_finite) || parse_strict_iso8601_date(trimmed).is_some();
            if would_coerce {
                ctx.warnings.push(ImportWarning::new(
                    ImportWarningKind::CoercedValue,
                    info.id.as_str(),
                    format!(
                        "text constant `{}` (`{raw}`) on info sheet `{}` exports untyped in `.prism` and may coerce on re-import",
                        c.name, info.title
                    ),
                ));
            }
        }
        constants_arr.push(json!({ "name": c.name, "value": c.value.display_text() }));
    }

    let mut obj = serde_json::Map::new();
    obj.insert(String::from("@class"), Value::String(String::from("InfoSheet")));
    obj.insert(String::from("$id"), Value::String(String::from(SCHEMA_INFO_SHEET)));
    obj.insert(String::from("uid"), Value::String(info_uid.to_owned()));
    obj.insert(String::from("fenID"), json!(fen));
    obj.insert(String::from("title"), Value::String(info.title.clone()));
    obj.insert(String::from("experimentDate"), Value::String(experiment_date));
    obj.insert(String::from("notesText"), Value::String(info.notes_markdown.clone()));
    obj.insert(String::from("constants"), Value::Array(constants_arr));
    obj.insert(String::from("uiState"), json!({ "columnNamesWidth": 150, "columnValuesWidth": 250, "constantPanelProportion": 0.4 }));
    obj.insert(String::from("selectedCellsRange"), json!({ "startCell": { "row": 0, "column": 0 }, "endCell": { "row": 0, "column": 0 } }));
    if let Some(first_linked) = info.linked_data_sheets.first().and_then(|id| sheet_id_to_uid.get(id)) {
        obj.insert(String::from("linkedDataSheetID"), Value::String(first_linked.clone()));
    }
    if let Some(c) = info.color_tag {
        obj.insert(String::from("highlightColor"), Value::String(format_rgba_hex(c)));
    }
    ctx.writer.add_dir(&format!("info/{info_uid}/"))?;
    ctx.writer.add_file(&format!("info/{info_uid}/sheet.json"), serde_json::to_vec_pretty(&Value::Object(obj))?)?;
    Ok(())
}

fn format_cell_value_unmasked(cell: &Cell, opts: &CsvOptions) -> String {
    let unmasked = Cell { value: cell.value.clone(), excluded: false };
    format_cell_token(&unmasked, opts)
}

fn collect_excluded_rows<'a>(cells: impl Iterator<Item = &'a Cell>) -> Vec<usize> {
    cells.enumerate().filter_map(|(r, c)| c.excluded.then_some(r)).collect()
}

fn format_row_ranges(rows: &[usize]) -> String {
    if rows.is_empty() {
        return String::new();
    }
    let mut parts = Vec::new();
    let mut iter = rows.iter().copied();
    let Some(mut start) = iter.next() else {
        return String::new();
    };
    let mut prev = start;
    for r in iter {
        if r == prev + 1 {
            prev = r;
        } else {
            parts.push(if start == prev { format!("{start}") } else { format!("{start}~{prev}") });
            start = r;
            prev = r;
        }
    }
    parts.push(if start == prev { format!("{start}") } else { format!("{start}~{prev}") });
    parts.join(",")
}

fn build_replicate_json(value_type: &str, decimals: Option<u8>, row_count: usize, excluded_rows: &[usize], censored_rows: &[usize]) -> Value {
    let mut map = serde_json::Map::new();
    map.insert(String::from("@class"), Value::String(String::from("DriverReplicate")));
    map.insert(String::from("valueType"), Value::String(value_type.to_owned()));
    let is_numeric = matches!(value_type, "real" | "int");
    if is_numeric {
        map.insert(String::from("commonAttributes"), json!(["NUMERIC"]));
        map.insert(String::from("significantDigitsCount"), json!(7));
    }
    if value_type != "string"
        && let Some(d) = decimals
    {
        map.insert(String::from("decimalsLength"), json!(d));
    }
    if row_count > 0 {
        map.insert(String::from("firstRow"), json!(0));
        map.insert(String::from("lastRow"), json!(row_count - 1));
    }
    let mut cell_attrs = Vec::new();
    if !excluded_rows.is_empty() {
        cell_attrs.push(json!({ "rows": format_row_ranges(excluded_rows), "attributes": ["EXCLUDED"] }));
    }
    if !censored_rows.is_empty() {
        cell_attrs.push(json!({ "rows": format_row_ranges(censored_rows), "attributes": ["CENSORED"] }));
    }
    if !cell_attrs.is_empty() {
        map.insert(String::from("cellAttributes"), Value::Array(cell_attrs));
    }
    Value::Object(map)
}

fn extract_row_titles(archetype: &TableArchetype) -> &[String] {
    match archetype {
        TableArchetype::Xy(t) => &t.row_titles,
        TableArchetype::Column(t) => &t.row_titles,
        TableArchetype::Grouped(t) => &t.row_titles,
        TableArchetype::Contingency(t) => &t.row_titles,
        TableArchetype::Survival(t) => &t.row_titles,
        TableArchetype::PartsOfWhole(t) => &t.slice_labels,
        TableArchetype::MultipleVariables(t) => &t.row_titles,
        TableArchetype::Nested(t) => &t.row_titles,
    }
}

fn resolve_replicate_decimals(explicit: Option<u8>, csv_rows: &[Vec<String>], subcol: usize) -> Option<u8> {
    match explicit {
        Some(0) => None,
        Some(d) => Some(d.min(15)),
        None => infer_decimals_from_tokens(csv_rows.iter().filter_map(|r| r.get(subcol).map(String::as_str))),
    }
}

fn infer_decimals_from_tokens<'a>(tokens: impl Iterator<Item = &'a str>) -> Option<u8> {
    let mut max_frac: usize = 0;
    for raw in tokens {
        let s = raw.trim();
        if s.is_empty() || s.parse::<f64>().is_err() {
            continue;
        }
        if let Some((_, frac)) = s.split_once('.') {
            if let Some((mantissa_frac, _)) = frac.split_once(['e', 'E']) {
                max_frac = max_frac.max(mantissa_frac.len().max(6));
            } else {
                max_frac = max_frac.max(frac.trim_end_matches('0').len());
            }
        }
    }
    if max_frac == 0 { None } else { u8::try_from(max_frac.min(15)).ok() }
}

fn normalize_datetime_unit(unit_label: &str) -> &'static str {
    match unit_label.trim().to_ascii_lowercase().as_str() {
        "ms" | "msec" | "millisecond" | "milliseconds" => "Milliseconds",
        "s" | "sec" | "secs" | "second" | "seconds" => "Seconds",
        "m" | "min" | "mins" | "minute" | "minutes" => "Minutes",
        "h" | "hr" | "hrs" | "hour" | "hours" => "Hours",
        "d" | "day" | "days" => "Days",
        "wk" | "wks" | "week" | "weeks" => "Weeks",
        _ => "Hours",
    }
}

fn requires_numeric_elapsed_x(xy: &curvebook_doc::XyTable, unit_label: &str) -> bool {
    let milliseconds_per_unit = elapsed_unit_seconds_factor(unit_label) * 1_000.0;
    xy.x_cells
        .iter()
        .filter_map(|row| row.first().and_then(|cell| cell.value.finite_f64()))
        .any(|v| elapsed_milliseconds(v, milliseconds_per_unit).is_none())
}

fn elapsed_milliseconds(value: f64, milliseconds_per_unit: f64) -> Option<u64> {
    let abs_ms = value.abs() * milliseconds_per_unit;
    let rounded = abs_ms.round();
    // Allow floating-point noise from unit conversion, while preserving genuinely fractional milliseconds.
    if !abs_ms.is_finite() || rounded >= u64::MAX as f64 || (abs_ms - rounded).abs() > abs_ms * (2.0 * f64::EPSILON) {
        return None;
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    Some(rounded as u64)
}

fn format_elapsed_hms(total_ms: u64, negative: bool) -> String {
    let sign = if negative && total_ms != 0 { "-" } else { "" };
    let total_whole_secs = total_ms / 1_000;
    let ms = total_ms % 1_000;
    let hours = total_whole_secs / 3_600;
    let mins = (total_whole_secs % 3_600) / 60;
    let secs = total_whole_secs % 60;
    if ms == 0 {
        format!("{sign}{hours}:{mins:02}:{secs:02}")
    } else {
        let frac_buf = format!("{ms:03}");
        let frac = frac_buf.trim_end_matches('0');
        format!("{sign}{hours}:{mins:02}:{secs:02}.{frac}")
    }
}

fn nearest_floating_note_color(c: Rgba8) -> &'static str {
    let mut best = "yellow";
    let mut best_dist = i32::MAX;
    for (name, color) in FLOATING_NOTE_COLORS {
        let dr = i32::from(c.r) - i32::from(color.r);
        let dg = i32::from(c.g) - i32::from(color.g);
        let db = i32::from(c.b) - i32::from(color.b);
        let dist = dr * dr + dg * dg + db * db;
        if dist < best_dist {
            best_dist = dist;
            best = name;
        }
    }
    best
}

fn write_data_sheet_floating_notes(ctx: &mut ExportCtx<'_>, notes: &[FloatingNote], sheet_uid: &str) -> Result<Vec<String>, FormatError> {
    if notes.is_empty() {
        return Ok(Vec::new());
    }
    ctx.writer.add_dir(&format!("data/sheets/{sheet_uid}/floating_notes/"))?;
    let mut uids = Vec::with_capacity(notes.len());
    for note in notes {
        let note_uid = ctx.alloc.next_uid();
        let fen = ctx.alloc.next_fen_id();
        #[allow(clippy::cast_possible_truncation)]
        let pos_x = note.bounds_pt.x.round() as i64;
        #[allow(clippy::cast_possible_truncation)]
        let pos_y = note.bounds_pt.y.round() as i64;
        let pos = format!("{pos_x};{pos_y}");
        let width = note.bounds_pt.width.max(160.0);
        let height = note.bounds_pt.height.max(90.0);
        let text_val = encode_floating_note_text(&note.body_markdown);
        let note_json = json!({
            "@class": "FloatingNote",
            "$id": SCHEMA_FLOATING_NOTE,
            "uid": note_uid,
            "fenID": fen,
            "color": nearest_floating_note_color(note.fill_color),
            "text": text_val,
            "position": pos,
            "positionCollapsed": pos,
            "size": { "width": width, "height": height },
            "screenWidth": { "width": 1920.0, "height": 1080.0 },
            "screenDPI": 96,
            "isAuto": false,
            "isCollapsed": note.minimized,
            "isReadOnly": false
        });
        ctx.writer.add_file(&format!("data/sheets/{sheet_uid}/floating_notes/{note_uid}.json"), serde_json::to_vec_pretty(&note_json)?)?;
        uids.push(note_uid);
    }
    Ok(uids)
}

fn encode_floating_note_text(body: &str) -> Value {
    let char_len = body.chars().count();
    let formatting = if char_len == 0 {
        Vec::new()
    } else {
        let range = if char_len == 1 { String::from("0") } else { format!("0~{}", char_len - 1) };
        vec![json!({ "range": range, "attributes": { "fontSize": 11.0 } })]
    };
    json!({
        "string": body,
        "version": 1,
        "formatting": formatting
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct InlineRichStyle {
    bold: bool,
    italic: bool,
    superscript: bool,
    subscript: bool,
}

fn encode_rich_text_value(markup: &str) -> Value {
    if !markup.contains('<') {
        return Value::String(markup.to_owned());
    }
    let mut plain = String::with_capacity(markup.len());
    let mut styled_chars: Vec<InlineRichStyle> = Vec::new();
    let mut style = InlineRichStyle::default();
    let mut any_tag = false;
    let bytes = markup.as_bytes();
    let mut idx = 0_usize;

    while idx < bytes.len() {
        let Some(rest) = markup.get(idx..) else {
            break;
        };
        if let Some((consumed, next_style)) = parse_inline_style_tag(rest, style) {
            style = next_style;
            any_tag = true;
            idx += consumed;
            continue;
        }
        let Some(ch) = rest.chars().next() else {
            break;
        };
        plain.push(ch);
        styled_chars.push(style);
        idx += ch.len_utf8();
    }

    if !any_tag || plain.is_empty() {
        return Value::String(markup.to_owned());
    }

    // Emit strictly non-overlapping, 0-based inclusive runs partitioning `0..=plain_chars-1`.
    let mut formatting = Vec::new();
    let mut start = 0_usize;
    while start < styled_chars.len() {
        let run_style = styled_chars.get(start).copied().unwrap_or_default();
        let mut end = start;
        while end + 1 < styled_chars.len() && styled_chars.get(end + 1).copied().unwrap_or_default() == run_style {
            end += 1;
        }
        let range = if start == end { format!("{start}") } else { format!("{start}~{end}") };
        let mut attrs = serde_json::Map::new();
        if run_style.bold {
            attrs.insert(String::from("fontWeight"), Value::String(String::from("bold")));
        }
        if run_style.italic {
            attrs.insert(String::from("italic"), Value::Bool(true));
        }
        if run_style.superscript {
            attrs.insert(String::from("baseline"), Value::String(String::from("superscript")));
        } else if run_style.subscript {
            attrs.insert(String::from("baseline"), Value::String(String::from("subscript")));
        }
        formatting.push(json!({ "range": range, "attributes": Value::Object(attrs) }));
        start = end + 1;
    }

    json!({
        "string": plain,
        "version": 1,
        "formatting": formatting
    })
}

fn parse_inline_style_tag(rest: &str, mut style: InlineRichStyle) -> Option<(usize, InlineRichStyle)> {
    if !rest.starts_with('<') {
        return None;
    }
    let close = rest.find('>')?;
    let raw_tag = rest.get(1..close)?.trim();
    match raw_tag.to_ascii_lowercase().as_str() {
        "b" => style.bold = true,
        "/b" => style.bold = false,
        "i" => style.italic = true,
        "/i" => style.italic = false,
        "sup" => {
            style.superscript = true;
            style.subscript = false;
        }
        "/sup" => style.superscript = false,
        "sub" => {
            style.subscript = true;
            style.superscript = false;
        }
        "/sub" => style.subscript = false,
        _ => return None,
    }
    Some((close + 1, style))
}
