//! `table.importPlateMap` command handler and microplate template resolution.

use curvebook_doc::{DataSheet, FloatingNote, ProjectDocument, RectPt, SheetId, validate_title};
use curvebook_format::parse_cbplate_json;
use curvebook_transform::{
    PlateGeometry, PlateGridBuildOptions, PlateKineticReducer, PlateMapTemplate, PlateSourceExtraction, PlateWellMatchMode, PlateWellRole,
    TargetArchetypeKind, build_plate_template_from_grids, extract_plate_grid_from_datasheet, extract_plate_values_from_analyzable_sheet,
    extract_plate_x_grid_from_datasheet, map_plate_to_datasheet_with_origins,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{CommandOutcome, EngineError, ErrorCode};

use super::super::parse_target_archetype_kind;
use crate::cmd::Ctx;
use crate::cmd::helpers::{parse_sheet_id, require_analyzable_data_sheet};

use super::assign_and_add_imported_sheet;

fn plate_geometry_schema(_gen: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({
        "anyOf": [
            { "type": "integer", "enum": [96, 384] },
            { "type": "string", "minLength": 1 }
        ]
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum PlateGeometryInput {
    Count(u64),
    Name(String),
}

impl PlateGeometryInput {
    pub(super) fn resolve(&self) -> Result<PlateGeometry, EngineError> {
        match self {
            Self::Count(96) => Ok(PlateGeometry::Wells96),
            Self::Count(384) => Ok(PlateGeometry::Wells384),
            Self::Count(n) => Err(EngineError::with_code(ErrorCode::BadInput, format!("unsupported plate well count `{n}` (expected 96 or 384)"))),
            Self::Name(raw) => match raw.trim().to_ascii_lowercase().as_str() {
                "wells96" | "wells_96" | "96" | "96-well" | "96well" => Ok(PlateGeometry::Wells96),
                "wells384" | "wells_384" | "384" | "384-well" | "384well" => Ok(PlateGeometry::Wells384),
                _ => Err(EngineError::with_code(ErrorCode::BadInput, format!("unsupported plate geometry `{raw}`"))),
            },
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum PlateValuesInput {
    Flat(Vec<Option<f64>>),
    Grid(Vec<Vec<Option<f64>>>),
}

impl PlateValuesInput {
    pub(super) fn into_flat_checked(self, geometry: PlateGeometry) -> Result<Vec<Option<f64>>, EngineError> {
        let flat = match self {
            Self::Flat(v) => {
                let expected = geometry.well_count();
                if v.len() != expected {
                    return Err(EngineError::with_code(
                        ErrorCode::BadInput,
                        format!("flat plate `values` length ({}) does not match {expected} wells for {geometry:?}", v.len()),
                    ));
                }
                v
            }
            Self::Grid(rows) => {
                let expected_rows = geometry.rows();
                let expected_cols = geometry.cols();
                if rows.len() != expected_rows {
                    return Err(EngineError::with_code(
                        ErrorCode::BadInput,
                        format!("2D plate `values` row count ({}) does not match {expected_rows}x{expected_cols} plate geometry", rows.len()),
                    ));
                }
                let mut flat = Vec::with_capacity(expected_rows * expected_cols);
                for (row_idx, row) in rows.into_iter().enumerate() {
                    if row.len() != expected_cols {
                        return Err(EngineError::with_code(
                            ErrorCode::BadInput,
                            format!(
                                "2D plate `values` row {row_idx} has {} column(s), expected {expected_cols} for {expected_rows}x{expected_cols} plate geometry",
                                row.len()
                            ),
                        ));
                    }
                    flat.extend(row);
                }
                flat
            }
        };
        for item in &flat {
            if let Some(num) = item
                && !num.is_finite()
            {
                return Err(EngineError::with_code(ErrorCode::BadInput, "plate well values cannot be NaN or infinite"));
            }
        }
        Ok(flat)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlateXWindowMeanInput {
    /// Inclusive lower X bound (finite, <= `x_max`).
    pub x_min: f64,
    /// Inclusive upper X bound (finite, >= `x_min`).
    pub x_max: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PlateReducerInput {
    /// Minimum active numeric reading across each well column.
    Min,
    /// Maximum active numeric reading across each well column.
    Max,
    /// Active numeric reading at zero-based row index.
    RowIndex(usize),
    /// Arithmetic mean of active numeric readings whose X lies in `[x_min, x_max]` (inclusive).
    XWindowMean(PlateXWindowMeanInput),
}

impl PlateReducerInput {
    fn into_transform(self) -> (PlateKineticReducer, String) {
        match self {
            Self::Min => (PlateKineticReducer::Min, String::from("min")),
            Self::Max => (PlateKineticReducer::Max, String::from("max")),
            Self::RowIndex(idx) => (PlateKineticReducer::RowIndex(idx), format!("row_index({idx})")),
            Self::XWindowMean(win) => {
                (PlateKineticReducer::XWindowMean { x_min: win.x_min, x_max: win.x_max }, format!("x_window_mean([{}, {}])", win.x_min, win.x_max))
            }
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlateSourceInput {
    /// Upstream DataSheet or UpToDate analyzable ResultSheet ID supplying per-well values.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Column header supplying per-well values when each row is a well (e.g. `"Net Area"`). Mutually exclusive with `reducer`.
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value_column: Option<String>,
    /// Kinetic reducer collapsing each well column into one reading (`"min"`, `"max"`, `{"row_index": n}`, `{"x_window_mean": {"x_min": a, "x_max": b}}`). Mutually exclusive with `value_column`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reducer: Option<PlateReducerInput>,
    /// Well matching strategy: `"by_well_id"` (default) or `"positional"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub match_wells: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ImportPlateMapParams {
    /// Optional target sheet ID.
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheet_id: Option<String>,
    /// Imported sheet title (default `Plate Data`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Plate geometry: 96, 384, `Wells96`, or `Wells384`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(schema_with = "plate_geometry_schema")]
    pub geometry: Option<PlateGeometryInput>,
    /// Flat (96/384) or 2D (8x12 / 16x24) plate readings array of finite numbers or nulls. Mutually exclusive with `source`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub values: Option<PlateValuesInput>,
    /// Upstream analyzable DataSheet or UpToDate ResultSheet source supplying per-well values. Mutually exclusive with `values`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<PlateSourceInput>,
    /// PlateMapTemplate object or `.cbplate` v1 / legacy JSON string. Mutually exclusive with `label_grid` / `layout_sheet_id`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template: Option<Value>,
    /// Array of per-well role definitions. Mutually exclusive with `label_grid` / `layout_sheet_id`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roles: Option<Vec<Value>>,
    /// Strict 8x12 or 16x24 literal text label grid (null/empty = Excluded). Mutually exclusive with `template`, `roles`, and `layout_sheet_id`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label_grid: Option<Vec<Vec<Option<String>>>>,
    /// DataSheet (or UpToDate analyzable ResultSheet) whose data cells form a strict 8x12 or 16x24 label grid. Mutually exclusive with `template`, `roles`, and `label_grid`.
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout_sheet_id: Option<String>,
    /// Optional strict 8x12 or 16x24 numeric X / concentration grid paired with `label_grid` or `layout_sheet_id`. Mutually exclusive with `x_grid_sheet_id`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x_grid: Option<Vec<Vec<Option<f64>>>>,
    /// Optional DataSheet (or UpToDate analyzable ResultSheet) whose data cells form a strict 8x12 or 16x24 numeric X grid. Mutually exclusive with `x_grid`.
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x_grid_sheet_id: Option<String>,
    /// Case-insensitive trimmed labels treated as Blank wells when building from `label_grid` / `layout_sheet_id`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blank_labels: Option<Vec<String>>,
    /// Case-insensitive trimmed labels treated as PositiveControl wells when building from `label_grid` / `layout_sheet_id`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub positive_control_labels: Option<Vec<String>>,
    /// Template name when building from `roles`, `label_grid`, or `layout_sheet_id`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template_name: Option<String>,
    /// X/concentration axis title (default `Concentration`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x_title: Option<String>,
    /// Target archetype (Grouped, XY, Column, MultipleVariables).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_kind: Option<String>,
    /// Subtract mean of Blank wells from Treatment readings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtract_blank_mean: Option<bool>,
}

pub(super) fn parse_plate_well_role(val: &Value) -> Result<PlateWellRole, EngineError> {
    if let Some(tag) = val.as_str() {
        return match tag.trim().to_ascii_lowercase().as_str() {
            "blank" => Ok(PlateWellRole::Blank),
            "positivecontrol" | "positive_control" | "positive-control" | "pos_ctrl" | "positive" => Ok(PlateWellRole::PositiveControl),
            "excluded" | "unused" | "skip" => Ok(PlateWellRole::Excluded),
            _ => Err(EngineError::with_code(ErrorCode::BadInput, format!("unknown plate well role `{tag}`"))),
        };
    }
    if let Ok(role) = crate::cmd::params::deserialize_strict::<PlateWellRole>(val, "/roles") {
        return Ok(role);
    }
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct RoleObj {
        role: Option<String>,
        group_name: Option<String>,
        dilution_x: Option<f64>,
        replicate: Option<usize>,
    }
    let obj: RoleObj = crate::cmd::params::deserialize_strict(val, "/roles")
        .map_err(|err| EngineError::with_code(ErrorCode::BadInput, format!("invalid plate well role: {}", err.message)))?;
    let reject_treatment_fields = |kind: &str| -> Result<(), EngineError> {
        if obj.group_name.is_some() || obj.dilution_x.is_some() || obj.replicate.is_some() {
            return Err(EngineError::with_code(
                ErrorCode::BadInput,
                format!("plate well role `{kind}` does not accept `group_name`, `dilution_x`, or `replicate`"),
            ));
        }
        Ok(())
    };
    if let Some(kind) = obj.role.as_deref() {
        match kind.trim().to_ascii_lowercase().as_str() {
            "blank" => {
                reject_treatment_fields(kind)?;
                return Ok(PlateWellRole::Blank);
            }
            "positivecontrol" | "positive_control" | "positive-control" | "pos_ctrl" | "positive" => {
                reject_treatment_fields(kind)?;
                return Ok(PlateWellRole::PositiveControl);
            }
            "excluded" | "unused" | "skip" => {
                reject_treatment_fields(kind)?;
                return Ok(PlateWellRole::Excluded);
            }
            "treatment" => {}
            _ => return Err(EngineError::with_code(ErrorCode::BadInput, format!("unknown plate well role `{kind}`"))),
        }
    }
    let group_name = obj.group_name.ok_or_else(|| EngineError::with_code(ErrorCode::BadInput, "treatment well role requires `group_name`"))?;
    let dilution_x = obj
        .dilution_x
        .filter(|x| x.is_finite())
        .ok_or_else(|| EngineError::with_code(ErrorCode::BadInput, "treatment well role requires finite `dilution_x`"))?;
    Ok(PlateWellRole::Treatment { group_name, dilution_x, replicate: obj.replicate.unwrap_or(1) })
}

fn parse_cbplate_value_to_template(raw: &str) -> Result<PlateMapTemplate, EngineError> {
    let file = parse_cbplate_json(raw)?;
    PlateMapTemplate::from_wells(file.name, file.geometry, file.x_title, file.wells).map_err(EngineError::from)
}

pub(super) fn parse_plate_template_obj(val: &Value, default_name: &str) -> Result<PlateMapTemplate, EngineError> {
    if val.as_object().is_some_and(|obj| obj.contains_key("format_version")) {
        let file: curvebook_format::PlateMapFile = crate::cmd::params::deserialize_strict(val, "/template")?;
        file.validate()?;
        return PlateMapTemplate::from_wells(file.name, file.geometry, file.x_title, file.wells).map_err(EngineError::from);
    }
    if let Ok(tpl) = crate::cmd::params::deserialize_strict::<PlateMapTemplate>(val, "/template") {
        tpl.validate()?;
        return Ok(tpl);
    }
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct TplObj {
        geometry: PlateGeometryInput,
        name: Option<String>,
        x_title: Option<String>,
        wells: Vec<Value>,
    }
    let obj: TplObj = crate::cmd::params::deserialize_strict(val, "/template")
        .map_err(|err| EngineError::with_code(ErrorCode::BadInput, format!("invalid plate `template` object: {}", err.message)))?;
    let geometry = obj.geometry.resolve()?;
    let wells: Vec<PlateWellRole> = obj.wells.iter().map(parse_plate_well_role).collect::<Result<_, _>>()?;
    PlateMapTemplate::from_wells(obj.name.as_deref().unwrap_or(default_name), geometry, obj.x_title.as_deref().unwrap_or("Concentration"), wells)
        .map_err(EngineError::from)
}

fn require_fresh_analyzable_data_sheet<'a>(doc: &'a ProjectDocument, id: &SheetId) -> Result<&'a DataSheet, EngineError> {
    if let Some(res) = doc.result_sheet(id)
        && !res.is_computed_up_to_date()
    {
        return Err(EngineError::with_code(
            ErrorCode::Conflict,
            format!("source result sheet `{id}` has status {:?}; recalculate so it is UpToDate before mapping plate values", res.status),
        )
        .with_remediation("Run `project.recalculate` before invoking `table.importPlateMap` on a ResultSheet.")
        .with_details(json!({ "sheet_id": id.as_str(), "status": format!("{:?}", res.status) })));
    }
    require_analyzable_data_sheet(doc, id)
}

fn parse_plate_match_mode(raw: Option<&str>) -> Result<PlateWellMatchMode, EngineError> {
    let Some(s) = raw else {
        return Ok(PlateWellMatchMode::ByWellId);
    };
    let norm: String = s.trim().chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect();
    match norm.as_str() {
        "bywellid" | "wellid" => Ok(PlateWellMatchMode::ByWellId),
        "positional" | "position" | "sequential" => Ok(PlateWellMatchMode::Positional),
        _ => Err(EngineError::with_code(
            ErrorCode::BadInput,
            format!("unknown `source.match_wells` mode `{s}` (expected `by_well_id` or `positional`)"),
        )),
    }
}

pub(super) fn resolve_plate_template_with_doc(
    doc: &ProjectDocument,
    p: &ImportPlateMapParams,
    default_name: &str,
    target_kind: TargetArchetypeKind,
) -> Result<(PlateGeometry, PlateMapTemplate, Vec<String>), EngineError> {
    let has_legacy = p.template.is_some() || p.roles.is_some();
    let has_grid = p.label_grid.is_some() || p.layout_sheet_id.is_some();
    if has_legacy && has_grid {
        return Err(EngineError::with_code(
            ErrorCode::BadInput,
            "cannot combine `template`/`roles` with `label_grid`/`layout_sheet_id` in `table.importPlateMap`",
        ));
    }
    if p.template.is_some() && p.roles.is_some() {
        return Err(crate::cmd::helpers::bad_input_ptr("/roles", "cannot combine `template` with `roles` in `table.importPlateMap`"));
    }
    if p.template.is_some() {
        if p.template_name.is_some() {
            return Err(crate::cmd::helpers::bad_input_ptr("/template_name", "`template_name` cannot be combined with `template`"));
        }
        if p.x_title.is_some() {
            return Err(crate::cmd::helpers::bad_input_ptr("/x_title", "`x_title` cannot be combined with `template`"));
        }
    }
    if p.x_title.is_some() && target_kind == TargetArchetypeKind::Column {
        return Err(crate::cmd::helpers::bad_input_ptr("/x_title", "top-level `x_title` is not applicable when `target_kind` is `Column`"));
    }
    if p.label_grid.is_some() && p.layout_sheet_id.is_some() {
        return Err(EngineError::with_code(ErrorCode::BadInput, "cannot specify both `label_grid` and `layout_sheet_id`"));
    }
    if p.x_grid.is_some() && p.x_grid_sheet_id.is_some() {
        return Err(EngineError::with_code(ErrorCode::BadInput, "cannot specify both `x_grid` and `x_grid_sheet_id`"));
    }
    let has_grid_aux = p.x_grid.is_some() || p.x_grid_sheet_id.is_some() || p.blank_labels.is_some() || p.positive_control_labels.is_some();
    if has_legacy && has_grid_aux {
        return Err(EngineError::with_code(
            ErrorCode::BadInput,
            "`x_grid`, `x_grid_sheet_id`, `blank_labels`, and `positive_control_labels` can only be used with `label_grid` or `layout_sheet_id`",
        ));
    }

    let geom_override = p.geometry.as_ref().map(PlateGeometryInput::resolve).transpose()?;
    if has_grid {
        let label_grid: Vec<Vec<String>> = if let Some(raw_grid) = &p.label_grid {
            raw_grid.iter().map(|row| row.iter().map(|cell| cell.clone().unwrap_or_default()).collect()).collect()
        } else if let Some(layout_id_raw) = p.layout_sheet_id.as_deref() {
            let layout_id = parse_sheet_id(layout_id_raw)?;
            let layout_sheet = require_fresh_analyzable_data_sheet(doc, &layout_id)?;
            let (_, extracted) = extract_plate_grid_from_datasheet(layout_sheet)?;
            extracted
        } else {
            return Err(EngineError::with_code(ErrorCode::BadInput, "missing `label_grid` or `layout_sheet_id`"));
        };

        let x_grid: Option<Vec<Vec<Option<f64>>>> = if let Some(raw_xg) = &p.x_grid {
            Some(raw_xg.clone())
        } else if let Some(x_id_raw) = p.x_grid_sheet_id.as_deref() {
            let x_id = parse_sheet_id(x_id_raw)?;
            let x_sheet = require_fresh_analyzable_data_sheet(doc, &x_id)?;
            let (_, extracted) = extract_plate_x_grid_from_datasheet(x_sheet)?;
            Some(extracted)
        } else {
            None
        };

        let opts = PlateGridBuildOptions {
            name: p.template_name.as_deref().unwrap_or(default_name).to_owned(),
            x_title: p.x_title.as_deref().unwrap_or("Concentration").to_owned(),
            blank_labels: p.blank_labels.clone().unwrap_or_default(),
            positive_control_labels: p.positive_control_labels.clone().unwrap_or_default(),
            target_kind,
        };
        let (tpl, warnings) = build_plate_template_from_grids(&label_grid, x_grid.as_deref(), &opts)?;
        if let Some(explicit_geom) = geom_override
            && explicit_geom != tpl.geometry
        {
            return Err(EngineError::with_code(
                ErrorCode::BadInput,
                format!("explicit `geometry` ({explicit_geom:?}) does not match label grid geometry ({:?})", tpl.geometry),
            ));
        }
        return Ok((tpl.geometry, tpl, warnings));
    }

    if let Some(tpl_val) = &p.template {
        let tpl = if let Some(json_str) = tpl_val.as_str() {
            parse_cbplate_value_to_template(json_str)?
        } else {
            parse_plate_template_obj(tpl_val, default_name)?
        };
        let geometry = geom_override.unwrap_or(tpl.geometry);
        return Ok((geometry, tpl, Vec::new()));
    }
    if let Some(roles_arr) = &p.roles {
        let geometry = geom_override
            .ok_or_else(|| EngineError::with_code(ErrorCode::BadInput, "table.importPlateMap requires `geometry` when `template` is omitted"))?;
        let wells: Vec<PlateWellRole> = roles_arr.iter().map(parse_plate_well_role).collect::<Result<_, _>>()?;
        let tpl_name = p.template_name.as_deref().unwrap_or(default_name);
        let x_title = p.x_title.as_deref().unwrap_or("Concentration");
        let tpl = PlateMapTemplate::from_wells(tpl_name, geometry, x_title, wells)?;
        return Ok((geometry, tpl, Vec::new()));
    }

    Err(EngineError::with_code(ErrorCode::BadInput, "table.importPlateMap requires one of `template`, `roles`, `label_grid`, or `layout_sheet_id`"))
}

fn append_plate_source_floating_note(sheet: &mut DataSheet, provenance_line: &str) {
    if let Some(note) = sheet.floating_notes.first_mut() {
        if !note.body_markdown.is_empty() {
            note.body_markdown.push('\n');
        }
        note.body_markdown.push_str(provenance_line);
    } else {
        sheet.floating_notes.push(FloatingNote::new(
            format!("{}-plate-source", sheet.id.as_str()),
            RectPt::new(12.0, 12.0, 260.0, 72.0),
            provenance_line.to_owned(),
        ));
    }
}

pub(crate) fn exec_import_plate_map(ctx: &mut Ctx<'_>, p: ImportPlateMapParams) -> Result<CommandOutcome, EngineError> {
    let title = p.title.as_deref().unwrap_or("Plate Data");
    validate_title(title)?;
    let target_kind = match p.target_kind.as_deref() {
        Some(raw_kind) => parse_target_archetype_kind(raw_kind)?,
        None => TargetArchetypeKind::Grouped,
    };
    if p.values.is_some() && p.source.is_some() {
        return Err(EngineError::with_code(ErrorCode::BadInput, "table.importPlateMap cannot specify both `values` and `source`"));
    }
    if p.values.is_none() && p.source.is_none() {
        return Err(EngineError::with_code(ErrorCode::BadInput, "table.importPlateMap requires either `values` or `source`"));
    }

    let (geometry, template, grid_warnings) = resolve_plate_template_with_doc(&ctx.session.doc, &p, title, target_kind)?;
    let (values, source_warnings, source_provenance): (Vec<Option<f64>>, Vec<String>, Option<String>) = if let Some(raw_vals) = p.values {
        (raw_vals.into_flat_checked(geometry)?, Vec::new(), None)
    } else if let Some(src) = p.source {
        if src.value_column.is_some() && src.reducer.is_some() {
            return Err(EngineError::with_code(
                ErrorCode::BadInput,
                "table.importPlateMap `source` cannot specify both `value_column` and `reducer`",
            ));
        }
        let (extraction, extractor_desc) = match (src.value_column, src.reducer) {
            (Some(col), None) => (PlateSourceExtraction::WellPerRow { value_column: col.clone() }, format!("value_column `{col}`")),
            (None, Some(red)) => {
                let (reducer, desc) = red.into_transform();
                (PlateSourceExtraction::WellPerColumn { reducer }, format!("reducer `{desc}`"))
            }
            _ => {
                return Err(EngineError::with_code(ErrorCode::BadInput, "table.importPlateMap `source` requires either `value_column` or `reducer`"));
            }
        };
        let match_mode = parse_plate_match_mode(src.match_wells.as_deref())?;
        let source_id = parse_sheet_id(&src.sheet_id)?;
        let source_sheet = require_fresh_analyzable_data_sheet(&ctx.session.doc, &source_id)?;
        let extracted = extract_plate_values_from_analyzable_sheet(source_sheet, geometry, &extraction, match_mode)?;
        let provenance = format!("Static plate snapshot from `{}` ({extractor_desc})", source_id.as_str());
        (extracted.values, extracted.warnings, Some(provenance))
    } else {
        return Err(EngineError::with_code(ErrorCode::BadInput, "table.importPlateMap requires either `values` or `source`"));
    };

    let subtract_blank_mean = p.subtract_blank_mean.unwrap_or(false);
    let mut mapped = map_plate_to_datasheet_with_origins(title, geometry, &values, &template, target_kind, subtract_blank_mean)?;
    if let Some(ref provenance) = source_provenance {
        append_plate_source_floating_note(&mut mapped.sheet, provenance);
    }

    let mut all_warnings = grid_warnings;
    all_warnings.extend(source_warnings);
    all_warnings.extend(mapped.warnings);
    let well_cell_map: Vec<Value> = mapped
        .well_cell_map
        .iter()
        .map(|entry| {
            json!({
                "well": entry.well,
                "row": entry.coord.row,
                "col": entry.coord.col,
                "subcol": entry.coord.subcol,
            })
        })
        .collect();

    let doc = &mut ctx.session.doc;
    let (sheet_id, sheet_title, rows, cols) = assign_and_add_imported_sheet(doc, mapped.sheet, p.sheet_id.as_deref())?;

    let mut outcome = CommandOutcome::mutated(
        "table.importPlateMap",
        format!("imported plate map into `{}`", sheet_id.as_str()),
        json!({
            "sheet_id": sheet_id.as_str(),
            "title": sheet_title,
            "geometry": geometry,
            "target_kind": target_kind,
            "subtract_blank_mean": subtract_blank_mean,
            "rows": rows,
            "cols": cols,
            "well_cell_map": well_cell_map,
            "warnings": all_warnings,
        }),
    );
    outcome.warnings = all_warnings;
    Ok(outcome)
}

// ---------------------------------------------------------------------------
// 25. table.importTidyLong
// ---------------------------------------------------------------------------
