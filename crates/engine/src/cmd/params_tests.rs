use serde::Deserialize;
use serde_json::json;

use super::*;

#[derive(Debug, Deserialize, PartialEq)]
struct CellUpdate {
    row: usize,
    col: usize,
    value: String,
}

#[derive(Debug, Deserialize, PartialEq)]
struct SetCellsParams {
    sheet_id: String,
    cells: Vec<CellUpdate>,
}

fn set_cells_schema() -> Value {
    let cell_schema = obj_schema(
        vec![
            ("row", int_schema("Zero-based row index", Some(0), None)),
            ("col", int_schema("Zero-based column index", Some(0), None)),
            ("value", str_schema("Cell text or numeric string")),
        ],
        &["row", "col", "value"],
        false,
    );
    obj_schema(
        vec![("sheet_id", non_empty_str_schema("Target sheet id")), ("cells", array_schema("Cells to update", cell_schema, Some(1), None))],
        &["sheet_id", "cells"],
        false,
    )
}

#[test]
fn reports_exact_json_pointer_for_missing_required_and_nested_array_errors() {
    let schema = set_cells_schema();

    let missing_sheet = parse_params::<SetCellsParams>(&schema, json!({ "cells": [] })).expect_err("missing sheet_id should fail");
    assert_eq!(missing_sheet.code, ErrorCode::BadInput);
    assert_eq!(missing_sheet.details.as_ref().and_then(|d| d.get("pointer")).and_then(Value::as_str), Some("/sheet_id"));

    let bad_nested = parse_params::<SetCellsParams>(
        &schema,
        json!({
            "sheet_id": "data_1",
            "cells": [
                { "row": "bad", "col": 0, "value": "1.2" }
            ]
        }),
    )
    .expect_err("bad nested integer should fail");
    assert_eq!(bad_nested.code, ErrorCode::BadInput);
    assert_eq!(bad_nested.details.as_ref().and_then(|d| d.get("pointer")).and_then(Value::as_str), Some("/cells/0/row"));
}

#[test]
fn canonical_params_decode_and_retired_aliases_are_rejected() {
    let schema = set_cells_schema();
    assert!(schema.get("x-aliases").is_none(), "retired x-aliases key must not be emitted");
    assert!(schema.get("x-deprecated-aliases").is_none(), "retired x-deprecated-aliases key must not be emitted");

    let canonical_parsed = parse_params::<SetCellsParams>(
        &schema,
        json!({
            "sheet_id": "data_1",
            "cells": [{ "row": 0, "col": 1, "value": "42" }]
        }),
    )
    .expect("canonical input should decode cleanly");
    assert_eq!(
        canonical_parsed,
        SetCellsParams { sheet_id: String::from("data_1"), cells: vec![CellUpdate { row: 0, col: 1, value: String::from("42") }] }
    );

    let retired = parse_params::<SetCellsParams>(
        &schema,
        json!({
            "sheetId": "data_1",
            "cells": [{ "row": 0, "col": 1, "value": "42" }]
        }),
    )
    .expect_err("retired alias must be rejected");
    assert_eq!(retired.code, ErrorCode::BadInput);

    // Unknown schema field with all required fields present suggests the closest property name.
    let extra_typo = parse_params::<SetCellsParams>(
        &schema,
        json!({
            "sheet_id": "data_1",
            "sheetId": "data_1",
            "cells": [{ "row": 0, "col": 1, "value": "42" }]
        }),
    )
    .expect_err("unknown extra field must be rejected");
    assert_eq!(extra_typo.code, ErrorCode::BadInput);
    assert!(extra_typo.message.contains("unknown field `sheetId`; did you mean `sheet_id`?"), "got: {}", extra_typo.message);
}

#[test]
fn escapes_rfc6901_special_characters_and_handles_refs() {
    let schema = json!({
        "$defs": {
            "positiveInt": { "type": "integer", "minimum": 1 }
        },
        "type": "object",
        "properties": {
            "a/b~c": { "$ref": "#/$defs/positiveInt" }
        },
        "required": ["a/b~c"]
    });
    let err = parse_params::<serde_json::Value>(&schema, json!({ "a/b~c": 0 })).expect_err("zero violates minimum 1");
    assert_eq!(err.details.as_ref().and_then(|d| d.get("pointer")).and_then(Value::as_str), Some("/a~1b~0c"));
}

#[test]
fn rejects_unknown_fields_on_closed_structs_even_if_schema_was_permissive() {
    #[derive(Debug, Deserialize, PartialEq)]
    struct LooseSchemaClosedStruct {
        #[serde(alias = "label")]
        title: Option<String>,
        nested: Option<CellUpdate>,
    }

    #[derive(Debug, Deserialize, PartialEq)]
    struct OpenPatchStruct {
        sheet_id: String,
        #[serde(flatten)]
        extra: Map<String, Value>,
    }

    #[derive(Debug, Deserialize, PartialEq)]
    struct EmptyCatchAllStruct {}

    let permissive_schema =
        obj_schema(vec![("title", nullable_schema(str_schema("Title"))), ("nested", nullable_schema(json!({ "type": "object" })))], &[], true);

    // Declared serde alias still works cleanly.
    let ok = parse_params::<LooseSchemaClosedStruct>(&permissive_schema, json!({ "label": "Dose" })).expect("serde alias accepted");
    assert_eq!(ok.title.as_deref(), Some("Dose"));

    // Unknown top-level field is rejected with exact RFC-6901 pointer and suggestion.
    let top_err = parse_params::<LooseSchemaClosedStruct>(&permissive_schema, json!({ "title": "Dose", "titel": "Typo" }))
        .expect_err("unknown top-level field must fail");
    assert_eq!(top_err.code, ErrorCode::BadInput);
    assert!(top_err.message.contains("unknown field `titel`; did you mean `title`?"), "got: {}", top_err.message);
    assert_eq!(top_err.details.as_ref().and_then(|d| d.get("pointer")).and_then(Value::as_str), Some("/titel"));

    // Unknown nested struct field is rejected with exact nested RFC-6901 pointer (and no noisy guess for `bogus`).
    let nested_err =
        parse_params::<LooseSchemaClosedStruct>(&permissive_schema, json!({ "nested": { "row": 0, "col": 1, "value": "5", "bogus": true } }))
            .expect_err("unknown nested field must fail");
    assert_eq!(nested_err.code, ErrorCode::BadInput);
    assert!(nested_err.message.contains("unknown field `bogus`"), "got: {}", nested_err.message);
    assert!(!nested_err.message.contains("did you mean"), "got: {}", nested_err.message);
    assert_eq!(nested_err.details.as_ref().and_then(|d| d.get("pointer")).and_then(Value::as_str), Some("/nested/bogus"));

    // Unknown nested struct field with a close typo suggests the right field.
    let nested_typo =
        parse_params::<LooseSchemaClosedStruct>(&permissive_schema, json!({ "nested": { "row": 0, "col": 1, "value": "5", "valeu": "6" } }))
            .expect_err("unknown nested typo must fail");
    assert!(nested_typo.message.contains("unknown field `valeu`; did you mean `value`?"), "got: {}", nested_typo.message);
    assert_eq!(nested_typo.details.as_ref().and_then(|d| d.get("pointer")).and_then(Value::as_str), Some("/nested/valeu"));

    // Explicit `#[serde(flatten)] Map<String, Value>` patch structs continue to collect extra keys.
    let patch_schema = obj_schema(vec![("sheet_id", non_empty_str_schema("Sheet"))], &["sheet_id"], true);
    let patch = parse_params::<OpenPatchStruct>(&patch_schema, json!({ "sheet_id": "g-1", "min": 0.0 })).expect("patch struct collects extra");
    assert_eq!(patch.extra.get("min"), Some(&json!(0.0)));

    // Explicit empty-properties catch-all schema (`{"properties": {}, "additionalProperties": true}`) stays permissive.
    let catchall_schema = json!({ "type": "object", "properties": {}, "additionalProperties": true });
    parse_params::<EmptyCatchAllStruct>(&catchall_schema, json!({ "sheet_id": "res-1" })).expect("catch-all schema allowed");
}

#[test]
fn deny_unknown_fields_struct_suggests_closest_field() {
    #[derive(Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct StrictStruct {
        _width: f64,
        _height: f64,
    }

    let err = deserialize_strict::<StrictStruct>(&json!({ "_widht": 10.0, "_height": 20.0 }), "").expect_err("typo must fail");
    assert_eq!(err.code, ErrorCode::BadInput);
    assert!(err.message.contains("unknown field `_widht`; did you mean `_width`?"), "got: {}", err.message);
}

#[test]
fn command_schema_inlines_defs_and_enforces_closed_objects() {
    #[derive(Debug, Deserialize, JsonSchema, PartialEq)]
    #[serde(rename_all = "snake_case")]
    enum Kind {
        Xy,
        Column,
    }

    #[derive(Debug, Deserialize, JsonSchema, PartialEq)]
    struct NestedCrop {
        #[schemars(range(min = 0.0))]
        left_pt: Option<f64>,
    }

    #[derive(Debug, Deserialize, JsonSchema, PartialEq)]
    #[serde(deny_unknown_fields)]
    struct SampleCmd {
        #[schemars(length(min = 1))]
        sheet_id: String,
        kind: Option<Kind>,
        #[schemars(range(min = 0))]
        row: Option<i64>,
        crop: Option<NestedCrop>,
    }

    #[derive(Debug, Deserialize, JsonSchema, PartialEq)]
    struct FlatTail {
        title: Option<String>,
    }

    #[derive(Debug, Deserialize, JsonSchema, PartialEq)]
    struct FlattenedCmd {
        #[schemars(length(min = 1))]
        sheet_id: String,
        #[serde(flatten)]
        tail: FlatTail,
    }

    #[derive(Debug, Deserialize, JsonSchema, PartialEq)]
    #[serde(deny_unknown_fields)]
    struct EmptyCmd {}

    let schema = command_schema::<SampleCmd>();
    assert!(schema.get("$defs").is_none(), "inlined schema must remove $defs: {schema}");
    assert_eq!(schema.get("additionalProperties"), Some(&json!(false)));
    assert!(schema.pointer("/properties/crop/anyOf/0/properties/left_pt").is_some(), "nested $ref must be inlined: {schema}");
    assert_eq!(schema.pointer("/properties/crop/anyOf/0/additionalProperties"), Some(&json!(false)));

    let ok = parse_params::<SampleCmd>(&schema, json!({ "sheet_id": "d1", "kind": null, "row": null, "crop": { "left_pt": 2.0 } }))
        .expect("valid canonical input and nulls");
    assert_eq!(ok.sheet_id, "d1");
    assert_eq!(ok.kind, None);
    assert_eq!(ok.row, None);

    let neg_row = parse_params::<SampleCmd>(&schema, json!({ "sheet_id": "d1", "row": -1 })).expect_err("negative row rejected");
    assert_eq!(neg_row.details.as_ref().and_then(|d| d.get("pointer")).and_then(Value::as_str), Some("/row"));

    let flat_schema = command_schema::<FlattenedCmd>();
    assert_eq!(flat_schema.get("additionalProperties"), Some(&json!(false)), "flattened fixed schema must be closed: {flat_schema}");
    assert!(flat_schema.pointer("/properties/title").is_some(), "flattened field missing: {flat_schema}");

    #[derive(Debug, Deserialize, JsonSchema, PartialEq)]
    struct LocalOpenPatch {
        #[schemars(length(min = 1))]
        sheet_id: String,
        #[serde(flatten)]
        extra: Map<String, Value>,
    }

    let open_schema = command_schema::<LocalOpenPatch>();
    assert_ne!(open_schema.get("additionalProperties"), Some(&json!(false)), "open flattened Map schema must stay open: {open_schema}");

    let empty_schema = command_schema::<EmptyCmd>();
    assert_eq!(empty_schema.get("additionalProperties"), Some(&json!(false)));
    assert_eq!(empty_schema.get("properties"), Some(&json!({})));
}

#[test]
fn unknown_engine_command_suggests_closest_registered_id() {
    let typo = super::super::unknown_command_error("sheet.creatData");
    assert_eq!(typo.code, ErrorCode::NotFound);
    assert!(typo.message.contains("unknown engine command `sheet.creatData`; did you mean `sheet.createData`?"), "got: {}", typo.message);

    let distant = super::super::unknown_command_error("totally.bogus.command");
    assert_eq!(distant.code, ErrorCode::NotFound);
    assert_eq!(distant.message, "unknown engine command `totally.bogus.command`");
}
