//! Clean-room data-only `.prism` structural archive writer (§6.3).
//!
//! [`export_prism_bytes`] produces a deterministic, clean-room ID-indexed ZIP container matching
//! the open UTF-8 JSON/CSV schema of external `.prism` archives and round-tripping cleanly through
//! CurveBook's own `.prism` importer.

mod data;
mod format_meta;
mod preflight;
mod richtext;
mod xy_x;

pub use preflight::preflight_archive_export;

use std::collections::BTreeMap;

use curvebook_doc::{ConstantValue, DataSheet, FloatingNote, InfoSheet, ProjectDocument, SheetId, TableArchetype, XColumnMode};
use curvebook_palette::Rgba8;
use serde_json::{Value, json};

use crate::schema::parse_strict_iso8601_date;
use curvebook_format_core::archive::validate_project_document;
use curvebook_format_core::error::{FormatError, ImportWarning, ImportWarningKind};
use curvebook_format_core::export_preflight::ExportPreflight;
use curvebook_format_core::zip::ZipWriter;

use self::data::{extract_row_titles, normalize_datetime_unit, prepare_archetype_export, stream_data_sheet_csv};
use self::format_meta::{build_replicate_json, resolve_row_title_format_attrs};
use self::preflight::push_preflight_warnings;
use self::richtext::{encode_floating_note_text, encode_rich_text_value, format_rgba_hex, nearest_floating_note_color};

const SCHEMA_DOCUMENT: &str = "document.schema.json";
const SCHEMA_DATA_SHEET: &str = "sheets/data_sheet/data_sheet.schema.json";
const SCHEMA_DATA_TABLE: &str = "sheets/data_sheet/data_table/data_table.schema.json";
const SCHEMA_DATA_STORAGE: &str = "sheets/data_sheet/data_table/data_table_storage.schema.json";
pub(super) const SCHEMA_DATA_SET: &str = "sheets/data_sheet/data_table/data_set.schema.json";
const SCHEMA_INFO_SHEET: &str = "sheets/info_sheet/info_sheet.schema.json";
const SCHEMA_FLOATING_NOTE: &str = "floating_note/floating_note.schema.json";
const DETERMINISTIC_TIMESTAMP: &str = "1970-01-01T00:00:00Z";
const MIN_FORMAT_APP_VERSION_KEY: &str = "minPrismVersion";

/// Result of exporting a CurveBook project to a data-only `.prism` container.
#[derive(Debug, Clone, PartialEq)]
pub struct ArchiveExportReport {
    pub bytes: Vec<u8>,
    pub preflight: ExportPreflight,
    pub warnings: Vec<ImportWarning>,
}

#[derive(Debug, Default)]
pub(super) struct ArchiveIdAlloc {
    next_uuid: u64,
    next_fen: u64,
}

impl ArchiveIdAlloc {
    pub(super) fn next_uid(&mut self) -> String {
        self.next_uuid += 1;
        format!("A1000000-0000-4000-8000-{:012X}", self.next_uuid)
    }

    pub(super) fn next_fen_id(&mut self) -> u64 {
        self.next_fen += 1;
        self.next_fen
    }
}

pub(super) struct ExportCtx<'a> {
    pub(super) writer: &'a mut ZipWriter,
    pub(super) alloc: ArchiveIdAlloc,
    pub(super) sheet_attrs: serde_json::Map<String, Value>,
    pub(super) warnings: &'a mut Vec<ImportWarning>,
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
    let rt_attrs = resolve_row_title_format_attrs(ds.format_metadata.as_ref(), row_count);
    let rt_uid = if has_row_titles || !row_factor_title.is_empty() || !rt_attrs.is_empty() {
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
            "replicates": [build_replicate_json("string", None, row_count, &[], &rt_attrs)]
        });
        ctx.writer.add_file(&format!("data/sets/{uid}.json"), serde_json::to_vec_pretty(&rt_json)?)?;
        Some(uid)
    } else {
        None
    };

    let prepared = prepare_archetype_export(ctx, ds)?;
    let (csv_text, ncols) = stream_data_sheet_csv(ds, row_titles, rt_uid.is_some(), &prepared, row_count);

    ctx.writer.add_dir(&format!("data/tables/{table_uid}/"))?;
    ctx.writer.add_file(&format!("data/tables/{table_uid}/data.csv"), csv_text.into_bytes())?;

    let content_json = json!({
        "$id": SCHEMA_DATA_STORAGE,
        "numberOfColumns": ncols,
        "numberOfRows": row_count,
        "version": 1
    });
    ctx.writer.add_file(&format!("data/tables/{table_uid}/content.json"), serde_json::to_vec_pretty(&content_json)?)?;

    let mut table_obj = serde_json::Map::new();
    table_obj.insert(String::from("@class"), Value::String(prepared.table_class.to_owned()));
    table_obj.insert(String::from("$id"), Value::String(String::from(SCHEMA_DATA_TABLE)));
    table_obj.insert(String::from("uid"), Value::String(table_uid));
    table_obj.insert(String::from("format"), Value::String(prepared.table_format.to_owned()));
    table_obj.insert(String::from("dataFormat"), Value::String(prepared.data_format.to_owned()));
    table_obj.insert(String::from("dataSets"), json!(prepared.y_uids));
    if let Some(rc) = prepared.reps_count {
        table_obj.insert(String::from("replicatesCount"), json!(rc));
    }
    if let Some(uid) = rt_uid {
        table_obj.insert(String::from("rowTitlesDataSet"), Value::String(uid));
    }
    if let Some(ref x) = prepared.x_meta {
        table_obj.insert(String::from("xDataSet"), Value::String(x.uid.clone()));
        table_obj.insert(String::from("xDataSetFormat"), Value::String(x.format.to_owned()));
    }
    if let Some(ref st_uid) = prepared.subcol_titles_uid {
        table_obj.insert(String::from("subcolumnTitlesDataSet"), Value::String(st_uid.clone()));
    }

    let mut sheet_obj = serde_json::Map::new();
    sheet_obj.insert(String::from("@class"), Value::String(String::from("DataSheet")));
    sheet_obj.insert(String::from("$id"), Value::String(String::from(SCHEMA_DATA_SHEET)));
    sheet_obj.insert(String::from("uid"), Value::String(sheet_uid.to_owned()));
    sheet_obj.insert(String::from("fenID"), json!(sheet_fen));
    sheet_obj.insert(String::from("title"), encode_rich_text_value(&ds.title));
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
    if prepared.subcol_titles_uid.is_some() {
        sheet_flags.push("DATASETS_USES_OWN_TITLES");
    }
    if !sheet_flags.is_empty() {
        sheet_obj.insert(String::from("flags"), json!(sheet_flags));
    }
    sheet_obj.insert(String::from("table"), Value::Object(table_obj));
    sheet_obj.insert(String::from("font"), json!({ "family": "Arial", "size": 10.0 }));
    sheet_obj.insert(String::from("titleWidth"), json!(70));
    sheet_obj.insert(String::from("xSubColWidth"), json!(70));
    sheet_obj.insert(String::from("maxDataSets"), json!(prepared.y_uids.len()));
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
            XColumnMode::DateOrElapsedTime { unit_label } => normalize_datetime_unit(unit_label).unwrap_or("Minutes"),
            _ => "Minutes",
        },
        _ => "Minutes",
    };
    let mut dt_conv = serde_json::Map::new();
    dt_conv.insert(String::from("units"), Value::String(dt_units.to_owned()));
    dt_conv.insert(String::from("flags"), json!(["ZERO_DATE", "AUTO_UNITS"]));
    if let Some(zd) = ds.format_metadata.as_ref().and_then(|fm| fm.x_zero_date.as_deref()).map(str::trim).filter(|s| !s.is_empty()) {
        dt_conv.insert(String::from("zeroDate"), Value::String(zd.to_owned()));
    }
    let subcol_title_type =
        ds.format_metadata.as_ref().and_then(|fm| fm.subcolumn_title_type.as_deref()).map(str::trim).filter(|s| !s.is_empty()).unwrap_or("default");
    sheet_obj.insert(String::from("subColumnTitleType"), Value::String(subcol_title_type.to_owned()));
    sheet_obj.insert(String::from("dateTimeConversion"), Value::Object(dt_conv));

    ctx.writer.add_dir(&format!("data/sheets/{sheet_uid}/"))?;
    let note_uids = write_data_sheet_floating_notes(ctx, &ds.floating_notes, sheet_uid)?;
    if !note_uids.is_empty() {
        sheet_obj.insert(String::from("floatingNotes"), json!(note_uids));
    }
    ctx.writer.add_file(&format!("data/sheets/{sheet_uid}/sheet.json"), serde_json::to_vec_pretty(&Value::Object(sheet_obj))?)?;
    Ok(())
}

fn write_info_sheet_entry(
    ctx: &mut ExportCtx<'_>,
    info: &InfoSheet,
    info_uid: &str,
    sheet_id_to_uid: &BTreeMap<SheetId, String>,
) -> Result<(), FormatError> {
    // Info-sheet floating notes and extra linked_data_sheets (>1) are already reported via
    // `preflight_archive_export` -> `push_preflight_warnings` (`CB-811`).
    ctx.sheet_attrs.insert(info_uid.to_owned(), build_sheet_attr_obj(&info.title, info.color_tag, false));
    let fen = ctx.alloc.next_fen_id();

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
            let body = trimmed.strip_prefix(['+', '-', '\u{2212}']).unwrap_or(trimmed);
            let has_leading_zero = body.as_bytes().first() == Some(&b'0') && body.as_bytes().get(1).is_some_and(u8::is_ascii_digit);
            let would_coerce =
                (!has_leading_zero && trimmed.parse::<f64>().is_ok_and(f64::is_finite)) || parse_strict_iso8601_date(trimmed).is_some();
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
        let value_json = match &c.value {
            ConstantValue::Text(s) => encode_rich_text_value(s),
            _ => Value::String(c.value.display_text()),
        };
        constants_arr.push(json!({ "name": c.name, "value": value_json }));
    }

    let mut obj = serde_json::Map::new();
    obj.insert(String::from("@class"), Value::String(String::from("InfoSheet")));
    obj.insert(String::from("$id"), Value::String(String::from(SCHEMA_INFO_SHEET)));
    obj.insert(String::from("uid"), Value::String(info_uid.to_owned()));
    obj.insert(String::from("fenID"), json!(fen));
    obj.insert(String::from("title"), encode_rich_text_value(&info.title));
    obj.insert(String::from("experimentDate"), Value::String(experiment_date));
    obj.insert(String::from("notesText"), encode_rich_text_value(&info.notes_markdown));
    if let Some(ref alert) = info.alert_text
        && !alert.trim().is_empty()
    {
        obj.insert(String::from("alertText"), encode_rich_text_value(alert));
    }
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
