//! Strict wire-contract sweeps for `curvebook-engine`:
//! 1. Exhaustive unknown-key rejection (top-level and nested objects) across every registered
//!    command in `curvebook_engine::cmd::registry()`.
//! 2. Exhaustive invalid-enum rejection across every schema-declared enum property (top-level
//!    and nested) in every registered command.
//! 3. `AnalysisSpec` option-effectivity sweep toggling every exposed boolean and enum knob on
//!    matching fixtures and asserting the resulting `AnalysisSpec` and/or `ResultSheet` changes.

use crate::prelude::*;
use std::collections::BTreeSet;

use curvebook_engine::cmd;

const UNKNOWN_KEY: &str = "__unknown_wire_key_probe__";
const UNKNOWN_NESTED_KEY: &str = "__unknown_nested_wire_key_probe__";
const INVALID_ENUM_SENTINEL: &str = "__invalid_enum_variant_probe__";

fn seed_wire_fixture() -> Result<Session, String> {
    let mut doc = ProjectDocument::new("Wire Contract Fixture").map_err(|e| e.to_string())?;
    doc.add_info_sheet(InfoSheet::new_preseeded("info-1", "Info").map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    doc.add_data_sheet(xy_sheet(
        "xy-1",
        "XY Data",
        "X",
        &[0.1, 1.0, 10.0, 100.0, 1000.0],
        &[("A", &[95.0, 80.0, 50.0, 20.0, 5.0]), ("B", &[98.0, 86.0, 58.0, 26.0, 8.0])],
    ))
    .map_err(|e| e.to_string())?;
    doc.add_data_sheet(col_sheet(
        "col-1",
        "Column Data",
        &[("A", &[10.0, 12.0, 11.0, 13.0]), ("B", &[24.0, 26.0, 25.0, 27.0]), ("C", &[40.0, 42.0, 41.0, 43.0])],
    ))
    .map_err(|e| e.to_string())?;
    doc.add_data_sheet(mv_sheet(
        "mv-1",
        "MV Data",
        &[],
        &[
            ("Cohort", Some(VariableRole::Categorical), &[Cell::text("Low"), Cell::text("High"), Cell::text("Low")]),
            ("Score", Some(VariableRole::Continuous), &[Cell::number(10.0), Cell::number(20.0), Cell::number(30.0)]),
        ],
    ))
    .map_err(|e| e.to_string())?;
    let mut session = Session::from_document(doc);
    for (cmd_id, params) in [
        ("sheet.createData", json!({ "sheet_id": "nested-1", "title": "Nested", "kind": "nested", "cols": 2, "rows": 3, "replicates": 2 })),
        ("stats.run", json!({ "sheet_id": "res-1", "source_sheet_id": "col-1", "kind": "one_way_anova" })),
        ("graph.create", json!({ "sheet_id": "gr-1", "data_sheet_id": "col-1", "kind": "column" })),
        ("layout.create", json!({ "sheet_id": "lay-1", "title": "Layout 1" })),
        ("project.createCheckpoint", json!({ "name": "cp-1" })),
        ("sheet.rename", json!({ "sheet_id": "col-1", "title": "Column Data 2" })),
        ("edit.undo", json!({})),
    ] {
        session.execute(cmd_id, params).map_err(|e| format!("fixture setup `{cmd_id}` failed: {e}"))?;
    }
    Ok(session)
}

fn execute_expect_rejected(session: &mut Session, cmd_id: &str, params: Value, context: &str) -> Result<(), String> {
    let before = session.clone();
    let res: Result<CommandOutcome, EngineError> = session.execute(cmd_id, params);
    match res {
        Ok(outcome) => Err(format!("`{cmd_id}` ({context}) unexpectedly succeeded: {:?}", outcome.payload)),
        Err(err) => {
            if err.message().contains("recovered from internal panic") {
                return Err(format!("`{cmd_id}` ({context}) panicked: {}", err.message()));
            }
            if err.code != ErrorCode::BadInput {
                return Err(format!("`{cmd_id}` ({context}) expected ErrorCode::BadInput, got {:?}: {}", err.code, err.message()));
            }
            if session != &before {
                return Err(format!("`{cmd_id}` ({context}) mutated Session on error"));
            }
            Ok(())
        }
    }
}

/// Synthesize a minimal valid placeholder value satisfying a JSON Schema node so that sibling
/// required fields pass validation and our injected unknown key or invalid enum is actually reached.
fn synthesize_minimal_value(schema: &Value, depth: usize) -> Value {
    if depth > 10 {
        return Value::Null;
    }
    let Some(obj) = schema.as_object() else {
        return Value::Null;
    };
    if let Some(Value::Array(variants)) = obj.get("enum")
        && let Some(first) = variants.first()
    {
        return first.clone();
    }
    if let Some(c) = obj.get("const") {
        return c.clone();
    }
    for comb in ["oneOf", "anyOf"] {
        if let Some(Value::Array(alts)) = obj.get(comb) {
            for alt in alts {
                if alt.get("type").and_then(Value::as_str) != Some("null") {
                    return synthesize_minimal_value(alt, depth + 1);
                }
            }
        }
    }
    let primary_type = match obj.get("type") {
        Some(Value::String(s)) => Some(s.as_str()),
        Some(Value::Array(arr)) => arr.iter().filter_map(Value::as_str).find(|t| *t != "null"),
        _ => None,
    };
    match primary_type {
        Some("string") => json!("probe"),
        Some("boolean") => json!(false),
        Some("integer") => {
            let min = obj.get("minimum").and_then(Value::as_i64).unwrap_or(0);
            json!(min.max(0))
        }
        Some("number") => {
            let min = obj.get("minimum").and_then(Value::as_f64).unwrap_or(0.0);
            json!(if min > 0.0 { min } else { 1.0 })
        }
        Some("array") => {
            let min_items = obj.get("minItems").and_then(Value::as_u64).unwrap_or(0) as usize;
            if min_items == 0 {
                json!([])
            } else {
                let item = obj.get("items").map_or(Value::Null, |it| synthesize_minimal_value(it, depth + 1));
                Value::Array(vec![item; min_items.min(2)])
            }
        }
        Some("object") => synthesize_required_object(obj, depth + 1),
        _ => {
            if obj.contains_key("properties") {
                synthesize_required_object(obj, depth + 1)
            } else {
                Value::Null
            }
        }
    }
}

fn synthesize_required_object(obj: &Map<String, Value>, depth: usize) -> Value {
    synthesize_required_object_for_cmd("", obj, depth)
}

fn default_sheet_id_for_cmd(cmd_id: &str) -> &'static str {
    if cmd_id.starts_with("graph.") {
        "gr-1"
    } else if cmd_id.starts_with("layout.") {
        "lay-1"
    } else if cmd_id.starts_with("analysis.") {
        "res-1"
    } else if cmd_id.starts_with("info.") {
        "info-1"
    } else if cmd_id.contains("Recode") || cmd_id.contains("Calculated") || cmd_id.contains("Variable") {
        "mv-1"
    } else {
        "col-1"
    }
}

fn synthesize_required_object_for_cmd(cmd_id: &str, obj: &Map<String, Value>, depth: usize) -> Value {
    let mut map = Map::new();
    let props = obj.get("properties").and_then(Value::as_object);
    if let Some(Value::Array(req)) = obj.get("required") {
        for key in req.iter().filter_map(Value::as_str) {
            let val =
                if key == "sheet_id" || key == "target_sheet_id" || key == "source_sheet_id" || key == "graph_sheet_id" || key == "layout_sheet_id" {
                    json!(default_sheet_id_for_cmd(cmd_id))
                } else {
                    props.and_then(|p| p.get(key)).map_or_else(|| json!("probe"), |s| synthesize_minimal_value(s, depth + 1))
                };
            map.insert(key.to_owned(), val);
        }
    }
    Value::Object(map)
}

/// Returns `true` if `schema` is a closed object (declares `additionalProperties: false` or has
/// explicit `properties` without `additionalProperties: true`).
fn is_closed_object_schema(obj: &Map<String, Value>) -> bool {
    if obj.get("additionalProperties") == Some(&Value::Bool(false)) {
        return true;
    }
    obj.get("properties").is_some_and(Value::is_object) && obj.get("additionalProperties").is_none()
}

/// Collect paths to every schema-declared `"enum"` field (or nullable `anyOf`/`oneOf` wrapping an enum)
/// directly reachable via object `properties` or array `items`.
fn collect_enum_probes(schema: &Value, prefix: &mut Vec<String>, out: &mut Vec<(Vec<String>, Value)>, depth: usize) {
    if depth > 10 {
        return;
    }
    let Some(obj) = schema.as_object() else {
        return;
    };
    if let Some(Value::Object(props)) = obj.get("properties") {
        for (k, prop_schema) in props {
            prefix.push(k.clone());
            if schema_has_string_enum(prop_schema) {
                out.push((prefix.clone(), prop_schema.clone()));
            } else {
                collect_enum_probes(prop_schema, prefix, out, depth + 1);
            }
            prefix.pop();
        }
    }
    for comb in ["anyOf", "oneOf"] {
        if let Some(Value::Array(alts)) = obj.get(comb) {
            for alt in alts {
                if alt.get("properties").is_some() {
                    collect_enum_probes(alt, prefix, out, depth + 1);
                }
            }
        }
    }
}

fn schema_has_string_enum(schema: &Value) -> bool {
    let Some(obj) = schema.as_object() else {
        return false;
    };
    if let Some(Value::Array(variants)) = obj.get("enum")
        && variants.iter().any(Value::is_string)
    {
        return true;
    }
    if obj.get("const").is_some_and(Value::is_string) {
        return true;
    }
    for comb in ["anyOf", "oneOf"] {
        if let Some(Value::Array(alts)) = obj.get(comb)
            && alts.iter().any(schema_has_string_enum)
        {
            return true;
        }
    }
    false
}

/// Build a JSON payload from `root_schema` setting the property chain `path` to `leaf_value`,
/// while filling required sibling fields along the path so schema validation reaches `path`.
fn build_payload_at_path(cmd_id: &str, root_schema: &Value, path: &[String], leaf_value: Value) -> Value {
    fn recurse(cmd_id: &str, schema: &Value, path: &[String], leaf_value: Value, depth: usize) -> Value {
        let Some(obj) = schema.as_object() else {
            return leaf_value;
        };
        if path.is_empty() {
            return leaf_value;
        }
        // Unwrap nullable anyOf/oneOf to the object branch containing `path[0]`.
        let effective_obj = if obj.get("properties").and_then(Value::as_object).is_some_and(|p| p.contains_key(&path[0])) {
            obj
        } else {
            let mut found = None;
            for comb in ["anyOf", "oneOf"] {
                if let Some(Value::Array(alts)) = obj.get(comb) {
                    for alt in alts {
                        if let Some(alt_obj) = alt.as_object()
                            && alt_obj.get("properties").and_then(Value::as_object).is_some_and(|p| p.contains_key(&path[0]))
                        {
                            found = Some(alt_obj);
                            break;
                        }
                    }
                }
            }
            found.unwrap_or(obj)
        };

        let mut base = match synthesize_required_object_for_cmd(cmd_id, effective_obj, depth + 1) {
            Value::Object(m) => m,
            _ => Map::new(),
        };
        let key = &path[0];
        let child_val = if path.len() == 1 {
            leaf_value
        } else if let Some(child_schema) = effective_obj.get("properties").and_then(Value::as_object).and_then(|p| p.get(key)) {
            recurse(cmd_id, child_schema, &path[1..], leaf_value, depth + 1)
        } else {
            leaf_value
        };
        base.insert(key.clone(), child_val);
        Value::Object(base)
    }

    recurse(cmd_id, root_schema, path, leaf_value, 0)
}

#[test]
fn engine_all_registered_commands_reject_unknown_keys() -> Result<(), String> {
    let mut session = seed_wire_fixture()?;
    let reg = cmd::registry();
    assert!(!reg.is_empty(), "engine command registry must not be empty");

    let mut checked_commands = BTreeSet::new();
    let mut nested_checks = 0usize;

    for spec in reg.specs() {
        let schema = (spec.input_schema)();
        let Some(root_obj) = schema.as_object() else {
            return Err(format!("command `{}` schema is not an object", spec.id));
        };

        // Commands that intentionally accept arbitrary top-level extra keys (open catch-all)
        // must explicitly declare `additionalProperties: true` (or a schema object) rather than false.
        let top_is_closed = is_closed_object_schema(root_obj);
        if top_is_closed {
            // 1. Bare unknown key on empty/minimal object.
            let mut bare = Map::new();
            bare.insert(UNKNOWN_KEY.to_owned(), json!(true));
            execute_expect_rejected(&mut session, spec.id, Value::Object(bare), "bare top-level unknown key")?;

            // 2. Unknown key alongside synthesized required fields so serde/schema validation
            //    rejects the unknown key even when required fields are present.
            let mut with_req = match synthesize_required_object(root_obj, 0) {
                Value::Object(m) => m,
                _ => Map::new(),
            };
            with_req.insert(UNKNOWN_KEY.to_owned(), json!("unexpected"));
            execute_expect_rejected(&mut session, spec.id, Value::Object(with_req), "top-level unknown key with required fields")?;
        }

        // 3. Nested closed-object properties must also reject unknown keys.
        if let Some(Value::Object(props)) = root_obj.get("properties") {
            for (prop_name, prop_schema) in props {
                let closed_nested = prop_schema.as_object().is_some_and(is_closed_object_schema)
                    || prop_schema
                        .get("anyOf")
                        .or_else(|| prop_schema.get("oneOf"))
                        .and_then(Value::as_array)
                        .is_some_and(|alts| alts.iter().any(|a| a.as_object().is_some_and(is_closed_object_schema)));
                if closed_nested {
                    let mut nested_val = Map::new();
                    nested_val.insert(UNKNOWN_NESTED_KEY.to_owned(), json!(123));
                    let payload = build_payload_at_path(spec.id, &schema, std::slice::from_ref(prop_name), Value::Object(nested_val));
                    execute_expect_rejected(&mut session, spec.id, payload, &format!("nested unknown key under `{prop_name}`"))?;
                    nested_checks += 1;
                }
            }
        }

        checked_commands.insert(spec.id);
    }

    assert_eq!(checked_commands.len(), reg.len(), "every registered command must be checked for unknown keys");
    assert!(nested_checks > 0, "expected nested closed-object unknown-key checks across engine commands");
    Ok(())
}

#[test]
fn engine_all_registered_commands_reject_invalid_enums() -> Result<(), String> {
    let mut session = seed_wire_fixture()?;
    let reg = cmd::registry();

    // Known enum-bearing string property names across engine commands that may be typed as
    // `"type": "string"` in JSON Schema and parsed via typed enums in the command handler.
    const STRING_ENUM_FIELD_NAMES: &[&str] = &[
        "kind",
        "archetype",
        "format",
        "scale",
        "axis",
        "theme",
        "preset",
        "direction",
        "mode",
        "method",
        "role",
        "subcolumn_mode",
        "design_hint",
        "error_bars",
        "orientation",
        "alignment",
        "position",
        "p_value_format",
        "alternative",
        "multiplicity",
        "weighting",
    ];

    let mut total_enum_checks = 0usize;
    let mut commands_with_enums = BTreeSet::new();

    for spec in reg.specs() {
        let schema = (spec.input_schema)();
        let mut prefix = Vec::new();
        let mut enum_paths = Vec::new();
        collect_enum_probes(&schema, &mut prefix, &mut enum_paths, 0);

        let mut seen_paths: BTreeSet<Vec<String>> = BTreeSet::new();
        for (path, _enum_schema) in enum_paths {
            seen_paths.insert(path.clone());
            let payload = build_payload_at_path(spec.id, &schema, &path, json!(INVALID_ENUM_SENTINEL));
            let joined = path.join(".");
            execute_expect_rejected(&mut session, spec.id, payload, &format!("invalid schema enum at `{joined}`"))?;
            total_enum_checks += 1;
            commands_with_enums.insert(spec.id);
        }

        // Also probe top-level string-typed enum-like fields declared in `properties`.
        if let Some(props) = schema.get("properties").and_then(Value::as_object) {
            for (prop_name, prop_schema) in props {
                if !STRING_ENUM_FIELD_NAMES.contains(&prop_name.as_str()) {
                    continue;
                }
                let is_string_typed = match prop_schema.get("type") {
                    Some(Value::String(s)) => s == "string",
                    Some(Value::Array(arr)) => arr.iter().any(|v| v.as_str() == Some("string")),
                    _ => false,
                };
                if !is_string_typed {
                    continue;
                }
                let path = vec![prop_name.clone()];
                if !seen_paths.insert(path.clone()) {
                    continue;
                }
                let payload = build_payload_at_path(spec.id, &schema, &path, json!(INVALID_ENUM_SENTINEL));
                execute_expect_rejected(&mut session, spec.id, payload, &format!("invalid string enum at `{prop_name}`"))?;
                total_enum_checks += 1;
                commands_with_enums.insert(spec.id);
            }
        }
    }

    assert!(total_enum_checks >= 30, "expected >=30 enum rejection probes across engine registry, got {total_enum_checks}");
    assert!(commands_with_enums.len() >= 20, "expected >=20 commands with enum probes, got {}", commands_with_enums.len());
    Ok(())
}

// ===========================================================================
// AnalysisSpec option-effectivity sweep
// ===========================================================================

/// Fingerprint of a computed `ResultSheet` covering tabs, scalars, methods report, and status
/// so we can detect whether toggling an `AnalysisSpec` knob actually changed computation output.
fn result_sheet_fingerprint(session: &Session, result_id: &str) -> Result<Value, String> {
    let rs = session.document().result_sheet(&curvebook_doc::SheetId::new(result_id)).ok_or_else(|| format!("missing result sheet `{result_id}`"))?;
    Ok(json!({
        "status": format!("{:?}", rs.status),
        "tabs": rs.tabs,
        "scalars": rs.scalars,
        "pairwise_comparisons": rs.pairwise_comparisons,
        "fitted_curves": rs.fitted_curves,
        "checklist": rs.checklist,
        "p_value_format": rs.analysis.p_value_format,
    }))
}

fn seed_option_effectivity_session() -> Result<Session, String> {
    use curvebook_doc::{ColumnDesignHint, ContingencyTable, DataSheet, GroupedTable, NestedTable, SubcolumnMode, TableArchetype, XyTable};

    let mut doc = ProjectDocument::new("Option Effectivity Fixture").map_err(|e| e.to_string())?;

    // Column table (3 groups x 6 replicates, distinct means & variances for t-test/ANOVA/Levene/descriptive/freq/outlier)
    doc.add_data_sheet(col_sheet(
        "col-1",
        "Groups",
        &[
            ("Ctrl", &[10.1, 10.8, 9.5, 11.2, 10.4, 9.9]),
            ("TxA", &[15.2, 18.9, 13.4, 21.1, 16.0, 14.8]),
            ("TxB", &[24.5, 29.0, 22.1, 31.4, 26.2, 25.0]),
        ],
    ))
    .map_err(|e| e.to_string())?;

    // Column table with 2 groups for TwoGroupComparison / BlandAltman / MultipleRowTTests / ROC
    doc.add_data_sheet(col_sheet(
        "col-2g",
        "Two Groups",
        &[("Control", &[10.1, 11.4, 9.8, 12.2, 10.5, 11.0, 9.4, 11.9]), ("Treated", &[14.5, 16.2, 13.8, 17.9, 15.1, 16.8, 14.0, 18.4])],
    ))
    .map_err(|e| e.to_string())?;
    // Overlapping 2-group scores (`0 < AUC < 1`) so ROC CI methods produce distinct SE/CI/P values.
    doc.add_data_sheet(col_sheet(
        "col-roc",
        "ROC Overlapping Scores",
        &[("Control", &[10.1, 11.4, 9.8, 15.2, 10.5, 11.0, 9.4, 11.9]), ("Treated", &[14.5, 16.2, 10.8, 17.9, 15.1, 16.8, 14.0, 18.4])],
    ))
    .map_err(|e| e.to_string())?;

    // P-value column table for PValueStack
    doc.add_data_sheet(col_sheet("col-pval", "P Values", &[("P", &[0.001, 0.012, 0.035, 0.08, 0.25, 0.60])])).map_err(|e| e.to_string())?;

    // XY table with 2 replicates per X for linear/nonlinear/spline/AUC/simple logistic
    let mut xy = XyTable::new(SubcolumnMode::RawReplicates(2), 1, 6).map_err(|e| e.to_string())?;
    xy.x_title = String::from("Dose");
    xy.data_sets[0].title = String::from("Response");
    let xs = [1.0, 2.0, 4.0, 8.0, 16.0, 32.0];
    let y0 = [5.2, 12.8, 28.5, 55.1, 81.4, 94.2];
    let y1 = [6.1, 14.0, 31.2, 52.9, 84.0, 96.5];
    for r in 0..6 {
        xy.x_cells[r][0] = Cell::number(xs[r]);
        xy.data_sets[0].cells[r][0] = Cell::number(y0[r]);
        xy.data_sets[0].cells[r][1] = Cell::number(y1[r]);
    }
    doc.add_data_sheet(DataSheet::new("xy-rep", "XY Replicates", TableArchetype::Xy(xy)).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;

    // Binary-outcome XY table for SimpleLogisticRegression
    let mut xy_bin = XyTable::new(SubcolumnMode::Single, 1, 10).map_err(|e| e.to_string())?;
    xy_bin.x_title = String::from("Conc");
    xy_bin.data_sets[0].title = String::from("Outcome");
    for (r, (&x, &y)) in
        [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0].iter().zip([0.0, 0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0].iter()).enumerate()
    {
        xy_bin.x_cells[r][0] = Cell::number(x);
        xy_bin.data_sets[0].cells[r][0] = Cell::number(y);
    }
    doc.add_data_sheet(DataSheet::new("xy-bin", "XY Binary", TableArchetype::Xy(xy_bin)).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;

    // Grouped table (2 rows x 2 cols x 3 replicates) for FactorialAnova / RowStatistics / FractionOfTotal / MultipleRowTTests
    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(3), 2, 2).map_err(|e| e.to_string())?;
    grp.row_titles = vec![String::from("Low"), String::from("High")];
    grp.data_sets[0].title = String::from("Vehicle");
    grp.data_sets[1].title = String::from("Drug");
    let gvals = [[[10.0, 11.2, 9.8], [14.5, 15.8, 13.9]], [[18.0, 19.5, 17.2], [28.4, 30.1, 27.6]]];
    for r in 0..2 {
        for c in 0..2 {
            for rep in 0..3 {
                // Leave one cell empty so cell sizes are unbalanced and Type I vs Type III SS differ.
                if r == 1 && c == 1 && rep == 2 {
                    continue;
                }
                grp.data_sets[c].cells[r][rep] = Cell::number(gvals[r][c][rep]);
            }
        }
    }
    doc.add_data_sheet(DataSheet::new("grp-1", "Grouped", TableArchetype::Grouped(grp)).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;

    // Contingency 2x2 table
    let mut cont = ContingencyTable::new(2, 2).map_err(|e| e.to_string())?;
    cont.row_titles = vec![String::from("Treated"), String::from("Control")];
    cont.data_sets[0].title = String::from("Responded");
    cont.data_sets[1].title = String::from("NoResponse");
    cont.data_sets[0].cells[0][0] = Cell::number(18.0);
    cont.data_sets[0].cells[1][0] = Cell::number(7.0);
    cont.data_sets[1].cells[0][0] = Cell::number(6.0);
    cont.data_sets[1].cells[1][0] = Cell::number(17.0);
    doc.add_data_sheet(DataSheet::new("cont-1", "Contingency 2x2", TableArchetype::Contingency(cont)).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;

    // Nested table (2 groups x 3 subcolumns x 3 replicates)
    let mut nested = NestedTable::new(2, 3, 3).map_err(|e| e.to_string())?;
    nested.groups[0].title = String::from("Ctrl");
    nested.groups[1].title = String::from("Drug");
    for (c, group) in nested.groups.iter_mut().enumerate() {
        for (r, row) in group.cells.iter_mut().enumerate() {
            for (sub, cell) in row.iter_mut().enumerate() {
                let v = 10.0 + (c as f64) * 6.5 + (sub as f64) * 1.2 + (r as f64) * 0.4;
                *cell = Cell::number(v);
            }
        }
    }
    doc.add_data_sheet(DataSheet::new("nested-1", "Nested", TableArchetype::Nested(nested)).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;

    // MultipleVariables table for GLM / ANCOVA / CompetingRisks / CMH
    doc.add_data_sheet(mv_sheet(
        "mv-1",
        "Clinical MV",
        &[],
        &[
            (
                "Y",
                Some(VariableRole::Continuous),
                &[
                    Cell::number(12.1),
                    Cell::number(14.5),
                    Cell::number(15.2),
                    Cell::number(17.8),
                    Cell::number(20.4),
                    Cell::number(22.9),
                    Cell::number(24.1),
                    Cell::number(27.6),
                ],
            ),
            (
                "Group",
                Some(VariableRole::Categorical),
                &[
                    Cell::text("A"),
                    Cell::text("A"),
                    Cell::text("A"),
                    Cell::text("A"),
                    Cell::text("B"),
                    Cell::text("B"),
                    Cell::text("B"),
                    Cell::text("B"),
                ],
            ),
            (
                "Cov",
                Some(VariableRole::Continuous),
                &[
                    Cell::number(1.0),
                    Cell::number(2.0),
                    Cell::number(3.0),
                    Cell::number(4.0),
                    Cell::number(1.5),
                    Cell::number(2.5),
                    Cell::number(3.5),
                    Cell::number(4.5),
                ],
            ),
            (
                "Time",
                Some(VariableRole::Continuous),
                &[
                    Cell::number(2.0),
                    Cell::number(4.0),
                    Cell::number(6.0),
                    Cell::number(8.0),
                    Cell::number(3.0),
                    Cell::number(5.0),
                    Cell::number(7.0),
                    Cell::number(9.0),
                ],
            ),
            (
                "Event",
                Some(VariableRole::Continuous),
                &[
                    Cell::number(1.0),
                    Cell::number(2.0),
                    Cell::number(1.0),
                    Cell::number(0.0),
                    Cell::number(1.0),
                    Cell::number(1.0),
                    Cell::number(2.0),
                    Cell::number(0.0),
                ],
            ),
            (
                "Stratum",
                Some(VariableRole::Categorical),
                &[
                    Cell::text("S1"),
                    Cell::text("S1"),
                    Cell::text("S2"),
                    Cell::text("S2"),
                    Cell::text("S1"),
                    Cell::text("S1"),
                    Cell::text("S2"),
                    Cell::text("S2"),
                ],
            ),
            (
                "OutcomeBin",
                Some(VariableRole::Categorical),
                &[
                    Cell::text("No"),
                    Cell::text("Yes"),
                    Cell::text("No"),
                    Cell::text("No"),
                    Cell::text("Yes"),
                    Cell::text("Yes"),
                    Cell::text("Yes"),
                    Cell::text("No"),
                ],
            ),
            (
                "Counts",
                Some(VariableRole::Continuous),
                &[
                    Cell::number(2.0),
                    Cell::number(4.0),
                    Cell::number(5.0),
                    Cell::number(9.0),
                    Cell::number(11.0),
                    Cell::number(16.0),
                    Cell::number(18.0),
                    Cell::number(29.0),
                ],
            ),
        ],
    ))
    .map_err(|e| e.to_string())?;

    let _ = ColumnDesignHint::UnpairedReplicates;
    Ok(Session::from_document(doc))
}

fn run_spec_and_fingerprint(
    base_session: &Session,
    source_sheet_id: &str,
    spec_kind: curvebook_doc::AnalysisKind,
    mutate_spec: impl FnOnce(&mut curvebook_doc::AnalysisSpec),
) -> Result<(curvebook_doc::AnalysisSpec, Value), String> {
    let mut session = base_session.clone();
    let mut spec = curvebook_doc::AnalysisSpec::new("res-probe", source_sheet_id, spec_kind).map_err(|e| e.to_string())?;
    mutate_spec(&mut spec);
    let spec_json = serde_json::to_value(&spec).map_err(|e| e.to_string())?;
    session.execute("analysis.run", json!({ "spec": spec_json })).map_err(|e| format!("analysis.run failed on `{source_sheet_id}`: {e}"))?;
    let rs = session.document().result_sheet(&curvebook_doc::SheetId::new("res-probe")).ok_or_else(|| String::from("missing res-probe"))?;
    let fp = result_sheet_fingerprint(&session, "res-probe")?;
    Ok((rs.analysis.clone(), fp))
}

#[test]
fn analysis_spec_option_effectivity_sweep() -> Result<(), String> {
    use curvebook_doc::analysis::{AlternativeHypothesis, PowerOneSidedDirection};
    use curvebook_doc::{
        AnalysisKind, AncovaSpec, AreaUnderCurveSpec, AucBaseline, CmhSpec, CompetingRisksSpec, ContingencyMethod, ContingencySpec, DescriptiveSpec,
        FactorialAnovaSpec, FitMethod, FractionDenominator, FractionOfTotalSpec, FrequencyBinningRule, FrequencyDistributionSpec,
        FrequencyOutputMode, GlmDispersionMode, GlmFamily, GlmSpec, LeveneCenter, LeveneTestSpec, LinearRegressionSpec, LowessPreset,
        MixedModelDfMethod, MultipleRowTestsSpec, MultiplicityMethod, NestedAnalysisSpec, NonlinearFitSpec, OneWayAnovaSpec, OneWayMethod,
        PValueFormat, PValueStackMethod, PValueStackSpec, PowerAnalysisSpec, PowerEffectSpec, PowerSolveTarget, PowerTailMode, ProportionCiMethod,
        RegressionCiMethod, RocCiMethod, RocSpec, RowStatisticsSpec, RowSummaryKind, SimpleLogisticSpec, SplineLowessMethod, SplineLowessSpec,
        SumOfSquaresType, TwoGroupMethod, TwoGroupSpec, WeightingScheme,
    };

    let base = seed_option_effectivity_session()?;

    // Explicit minimal allowlist of true display/UI-only flags that intentionally change
    // `AnalysisSpec` without altering computed `ResultSheet` tabs/scalars.
    let display_only_allowlist: BTreeSet<&'static str> = BTreeSet::from([
        "DescriptiveSpec::save_as_default",
        "FrequencyDistributionSpec::create_histogram_graph",
        "LinearRegressionSpec::extend_line_to_x_intercept",
        "LinearRegressionSpec::confidence_bands",
        "LinearRegressionSpec::prediction_bands",
        "SimpleLogisticSpec::confidence_bands",
        "NonlinearFitSpec::confidence_bands",
        "NonlinearFitSpec::prediction_bands",
        "NonlinearFitSpec::create_summary_graph",
    ]);

    type KnobCase = (&'static str, &'static str, AnalysisKind, AnalysisKind);
    let cases: Vec<KnobCase> = vec![
        // TwoGroupSpec
        (
            "TwoGroupSpec::method",
            "col-2g",
            AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::UnpairedT, ..Default::default() }),
            AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::WelchT, ..Default::default() }),
        ),
        (
            "TwoGroupSpec::two_tailed",
            "col-2g",
            AnalysisKind::TwoGroupComparison(TwoGroupSpec { two_tailed: true, ..Default::default() }),
            AnalysisKind::TwoGroupComparison(TwoGroupSpec { two_tailed: false, ..Default::default() }),
        ),
        (
            "TwoGroupSpec::alternative",
            "col-2g",
            AnalysisKind::TwoGroupComparison(TwoGroupSpec { alternative: Some(AlternativeHypothesis::Greater), ..Default::default() }),
            AnalysisKind::TwoGroupComparison(TwoGroupSpec { alternative: Some(AlternativeHypothesis::Less), ..Default::default() }),
        ),
        (
            "TwoGroupSpec::compute_effect_sizes",
            "col-2g",
            AnalysisKind::TwoGroupComparison(TwoGroupSpec { compute_effect_sizes: false, ..Default::default() }),
            AnalysisKind::TwoGroupComparison(TwoGroupSpec { compute_effect_sizes: true, ..Default::default() }),
        ),
        (
            "TwoGroupSpec::permutation_p",
            "col-2g",
            AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::BrunnerMunzel, permutation_p: false, ..Default::default() }),
            AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::BrunnerMunzel, permutation_p: true, ..Default::default() }),
        ),
        // DescriptiveSpec
        (
            "DescriptiveSpec::run_normality_battery",
            "col-1",
            AnalysisKind::DescriptiveStats(DescriptiveSpec { run_normality_battery: false, ..Default::default() }),
            AnalysisKind::DescriptiveStats(DescriptiveSpec { run_normality_battery: true, ..Default::default() }),
        ),
        (
            "DescriptiveSpec::normality_only",
            "col-1",
            AnalysisKind::DescriptiveStats(DescriptiveSpec { normality_only: false, run_normality_battery: true, ..Default::default() }),
            AnalysisKind::DescriptiveStats(DescriptiveSpec { normality_only: true, run_normality_battery: true, ..Default::default() }),
        ),
        (
            "DescriptiveSpec::emit_qq_tabs",
            "col-1",
            AnalysisKind::DescriptiveStats(DescriptiveSpec { emit_qq_tabs: false, ..Default::default() }),
            AnalysisKind::DescriptiveStats(DescriptiveSpec { emit_qq_tabs: true, ..Default::default() }),
        ),
        (
            "DescriptiveSpec::save_as_default",
            "col-1",
            AnalysisKind::DescriptiveStats(DescriptiveSpec { save_as_default: false, ..Default::default() }),
            AnalysisKind::DescriptiveStats(DescriptiveSpec { save_as_default: true, ..Default::default() }),
        ),
        // OneWayAnovaSpec
        (
            "OneWayAnovaSpec::method",
            "col-1",
            AnalysisKind::OneWayAnova(OneWayAnovaSpec { method: OneWayMethod::OrdinaryAnova, ..Default::default() }),
            AnalysisKind::OneWayAnova(OneWayAnovaSpec { method: OneWayMethod::BrownForsytheAndWelch, ..Default::default() }),
        ),
        (
            "OneWayAnovaSpec::compute_effect_sizes",
            "col-1",
            AnalysisKind::OneWayAnova(OneWayAnovaSpec { compute_effect_sizes: false, ..Default::default() }),
            AnalysisKind::OneWayAnova(OneWayAnovaSpec { compute_effect_sizes: true, ..Default::default() }),
        ),
        (
            "OneWayAnovaSpec::multiplicity.method",
            "col-1",
            AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                multiplicity: curvebook_doc::MultiplicitySpec { method: MultiplicityMethod::None, ..Default::default() },
                ..Default::default()
            }),
            AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                multiplicity: curvebook_doc::MultiplicitySpec { method: MultiplicityMethod::TukeyHsd, ..Default::default() },
                ..Default::default()
            }),
        ),
        // FactorialAnovaSpec
        (
            "FactorialAnovaSpec::ss_type",
            "grp-1",
            AnalysisKind::FactorialAnova(FactorialAnovaSpec { ss_type: SumOfSquaresType::TypeIII, ..Default::default() }),
            AnalysisKind::FactorialAnova(FactorialAnovaSpec { ss_type: SumOfSquaresType::TypeI, ..Default::default() }),
        ),
        (
            "FactorialAnovaSpec::compute_effect_sizes",
            "grp-1",
            AnalysisKind::FactorialAnova(FactorialAnovaSpec { compute_effect_sizes: false, ..Default::default() }),
            AnalysisKind::FactorialAnova(FactorialAnovaSpec { compute_effect_sizes: true, ..Default::default() }),
        ),
        (
            "FactorialAnovaSpec::heteroscedasticity_test",
            "grp-1",
            AnalysisKind::FactorialAnova(FactorialAnovaSpec { heteroscedasticity_test: false, ..Default::default() }),
            AnalysisKind::FactorialAnova(FactorialAnovaSpec { heteroscedasticity_test: true, ..Default::default() }),
        ),
        // NestedAnalysisSpec
        (
            "NestedAnalysisSpec::df_method",
            "nested-1",
            AnalysisKind::NestedComparison(NestedAnalysisSpec { df_method: MixedModelDfMethod::Satterthwaite, ..Default::default() }),
            AnalysisKind::NestedComparison(NestedAnalysisSpec { df_method: MixedModelDfMethod::KenwardRoger, ..Default::default() }),
        ),
        // MultipleRowTestsSpec
        (
            "MultipleRowTestsSpec::paired",
            "grp-1",
            AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec { paired: false, ..Default::default() }),
            AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec { paired: true, ..Default::default() }),
        ),
        (
            "MultipleRowTestsSpec::nonparametric",
            "grp-1",
            AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec { nonparametric: false, ..Default::default() }),
            AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec { nonparametric: true, ..Default::default() }),
        ),
        (
            "MultipleRowTestsSpec::assume_equal_sd",
            "grp-1",
            AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec { assume_equal_sd: true, ..Default::default() }),
            AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec { assume_equal_sd: false, ..Default::default() }),
        ),
        // ContingencySpec
        (
            "ContingencySpec::method",
            "cont-1",
            AnalysisKind::Contingency(ContingencySpec { method: ContingencyMethod::FisherExact, ..Default::default() }),
            AnalysisKind::Contingency(ContingencySpec {
                method: ContingencyMethod::PearsonChiSquare { yates_continuity: false },
                ..Default::default()
            }),
        ),
        (
            "ContingencySpec::compute_odds_and_risk_ratios",
            "cont-1",
            AnalysisKind::Contingency(ContingencySpec { compute_odds_and_risk_ratios: false, ..Default::default() }),
            AnalysisKind::Contingency(ContingencySpec { compute_odds_and_risk_ratios: true, ..Default::default() }),
        ),
        (
            "ContingencySpec::compute_sensitivity_specificity",
            "cont-1",
            AnalysisKind::Contingency(ContingencySpec { compute_sensitivity_specificity: false, ..Default::default() }),
            AnalysisKind::Contingency(ContingencySpec { compute_sensitivity_specificity: true, ..Default::default() }),
        ),
        (
            "ContingencySpec::compute_phi_and_cramers_v",
            "cont-1",
            AnalysisKind::Contingency(ContingencySpec { compute_phi_and_cramers_v: false, ..Default::default() }),
            AnalysisKind::Contingency(ContingencySpec { compute_phi_and_cramers_v: true, ..Default::default() }),
        ),
        // LinearRegressionSpec
        (
            "LinearRegressionSpec::deming_model_ii",
            "xy-rep",
            AnalysisKind::LinearRegression(LinearRegressionSpec { deming_model_ii: false, ..Default::default() }),
            AnalysisKind::LinearRegression(LinearRegressionSpec { deming_model_ii: true, ..Default::default() }),
        ),
        (
            "LinearRegressionSpec::force_through_origin",
            "xy-rep",
            AnalysisKind::LinearRegression(LinearRegressionSpec { force_through_origin: false, ..Default::default() }),
            AnalysisKind::LinearRegression(LinearRegressionSpec { force_through_origin: true, ..Default::default() }),
        ),
        (
            "LinearRegressionSpec::standard_addition",
            "xy-rep",
            AnalysisKind::LinearRegression(LinearRegressionSpec { standard_addition: false, ..Default::default() }),
            AnalysisKind::LinearRegression(LinearRegressionSpec { standard_addition: true, ..Default::default() }),
        ),
        (
            "LinearRegressionSpec::extend_line_to_x_intercept",
            "xy-rep",
            AnalysisKind::LinearRegression(LinearRegressionSpec { extend_line_to_x_intercept: false, ..Default::default() }),
            AnalysisKind::LinearRegression(LinearRegressionSpec { extend_line_to_x_intercept: true, ..Default::default() }),
        ),
        (
            "LinearRegressionSpec::confidence_bands",
            "xy-rep",
            AnalysisKind::LinearRegression(LinearRegressionSpec { confidence_bands: false, ..Default::default() }),
            AnalysisKind::LinearRegression(LinearRegressionSpec { confidence_bands: true, ..Default::default() }),
        ),
        (
            "LinearRegressionSpec::prediction_bands",
            "xy-rep",
            AnalysisKind::LinearRegression(LinearRegressionSpec { prediction_bands: false, ..Default::default() }),
            AnalysisKind::LinearRegression(LinearRegressionSpec { prediction_bands: true, ..Default::default() }),
        ),
        // SimpleLogisticSpec
        (
            "SimpleLogisticSpec::emit_row_classification",
            "xy-bin",
            AnalysisKind::SimpleLogisticRegression(SimpleLogisticSpec { emit_row_classification: false, ..Default::default() }),
            AnalysisKind::SimpleLogisticRegression(SimpleLogisticSpec { emit_row_classification: true, ..Default::default() }),
        ),
        (
            "SimpleLogisticSpec::confidence_bands",
            "xy-bin",
            AnalysisKind::SimpleLogisticRegression(SimpleLogisticSpec { confidence_bands: false, ..Default::default() }),
            AnalysisKind::SimpleLogisticRegression(SimpleLogisticSpec { confidence_bands: true, ..Default::default() }),
        ),
        // NonlinearFitSpec
        (
            "NonlinearFitSpec::method",
            "xy-rep",
            AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec {
                method: FitMethod::LeastSquares,
                ..NonlinearFitSpec::new("straight_line")
            })),
            AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec {
                method: FitMethod::RobustCauchy,
                ..NonlinearFitSpec::new("straight_line")
            })),
        ),
        (
            "NonlinearFitSpec::weighting",
            "xy-rep",
            AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec {
                weighting: WeightingScheme::None,
                ..NonlinearFitSpec::new("straight_line")
            })),
            AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec {
                weighting: WeightingScheme::RelativeSquare,
                ..NonlinearFitSpec::new("straight_line")
            })),
        ),
        (
            "NonlinearFitSpec::profile_likelihood_ci",
            "xy-rep",
            AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec { profile_likelihood_ci: false, ..NonlinearFitSpec::new("straight_line") })),
            AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec { profile_likelihood_ci: true, ..NonlinearFitSpec::new("straight_line") })),
        ),
        (
            "NonlinearFitSpec::normality_of_residuals",
            "xy-rep",
            AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec { normality_of_residuals: false, ..NonlinearFitSpec::new("straight_line") })),
            AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec { normality_of_residuals: true, ..NonlinearFitSpec::new("straight_line") })),
        ),
        (
            "NonlinearFitSpec::homoscedasticity_test",
            "xy-rep",
            AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec { homoscedasticity_test: false, ..NonlinearFitSpec::new("straight_line") })),
            AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec { homoscedasticity_test: true, ..NonlinearFitSpec::new("straight_line") })),
        ),
        (
            "NonlinearFitSpec::emit_residuals_tab",
            "xy-rep",
            AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec { emit_residuals_tab: false, ..NonlinearFitSpec::new("straight_line") })),
            AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec { emit_residuals_tab: true, ..NonlinearFitSpec::new("straight_line") })),
        ),
        (
            "NonlinearFitSpec::emit_covariance_tab",
            "xy-rep",
            AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec { emit_covariance_tab: false, ..NonlinearFitSpec::new("straight_line") })),
            AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec { emit_covariance_tab: true, ..NonlinearFitSpec::new("straight_line") })),
        ),
        (
            "NonlinearFitSpec::emit_extra_gof",
            "xy-rep",
            AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec { emit_extra_gof: false, ..NonlinearFitSpec::new("straight_line") })),
            AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec { emit_extra_gof: true, ..NonlinearFitSpec::new("straight_line") })),
        ),
        (
            "NonlinearFitSpec::confidence_bands",
            "xy-rep",
            AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec { confidence_bands: false, ..NonlinearFitSpec::new("straight_line") })),
            AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec { confidence_bands: true, ..NonlinearFitSpec::new("straight_line") })),
        ),
        (
            "NonlinearFitSpec::prediction_bands",
            "xy-rep",
            AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec { prediction_bands: false, ..NonlinearFitSpec::new("straight_line") })),
            AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec { prediction_bands: true, ..NonlinearFitSpec::new("straight_line") })),
        ),
        (
            "NonlinearFitSpec::create_summary_graph",
            "xy-rep",
            AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec { create_summary_graph: false, ..NonlinearFitSpec::new("straight_line") })),
            AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec { create_summary_graph: true, ..NonlinearFitSpec::new("straight_line") })),
        ),
        // SplineLowessSpec
        (
            "SplineLowessSpec::method",
            "xy-rep",
            AnalysisKind::FitSplineLowess(SplineLowessSpec { method: SplineLowessMethod::NaturalCubicSpline, ..Default::default() }),
            AnalysisKind::FitSplineLowess(SplineLowessSpec { method: SplineLowessMethod::Lowess, ..Default::default() }),
        ),
        (
            "SplineLowessSpec::lowess_preset",
            "xy-rep",
            AnalysisKind::FitSplineLowess(SplineLowessSpec {
                method: SplineLowessMethod::Lowess,
                lowess_preset: LowessPreset::Fine,
                ..Default::default()
            }),
            AnalysisKind::FitSplineLowess(SplineLowessSpec {
                method: SplineLowessMethod::Lowess,
                lowess_preset: LowessPreset::Coarse,
                ..Default::default()
            }),
        ),
        (
            "SplineLowessSpec::emit_curve_coordinates_tab",
            "xy-rep",
            AnalysisKind::FitSplineLowess(SplineLowessSpec { emit_curve_coordinates_tab: false, ..Default::default() }),
            AnalysisKind::FitSplineLowess(SplineLowessSpec { emit_curve_coordinates_tab: true, ..Default::default() }),
        ),
        // AreaUnderCurveSpec
        (
            "AreaUnderCurveSpec::baseline",
            "xy-rep",
            AnalysisKind::AreaUnderCurve(AreaUnderCurveSpec { baseline: AucBaseline::Fixed { value: 0.0 }, ..Default::default() }),
            AnalysisKind::AreaUnderCurve(AreaUnderCurveSpec { baseline: AucBaseline::Fixed { value: 10.0 }, ..Default::default() }),
        ),
        (
            "AreaUnderCurveSpec::replicate_mode",
            "xy-rep",
            AnalysisKind::AreaUnderCurve(AreaUnderCurveSpec { replicate_mode: curvebook_doc::AucReplicateMode::RowMeanOnly, ..Default::default() }),
            AnalysisKind::AreaUnderCurve(AreaUnderCurveSpec {
                replicate_mode: curvebook_doc::AucReplicateMode::IndependentCohortsBailer,
                ..Default::default()
            }),
        ),
        // LeveneTestSpec
        (
            "LeveneTestSpec::center",
            "col-1",
            AnalysisKind::LeveneTest(LeveneTestSpec { center: LeveneCenter::Mean }),
            AnalysisKind::LeveneTest(LeveneTestSpec { center: LeveneCenter::Median }),
        ),
        // FrequencyDistributionSpec
        (
            "FrequencyDistributionSpec::binning_rule",
            "col-1",
            AnalysisKind::FrequencyDistribution(FrequencyDistributionSpec { binning_rule: FrequencyBinningRule::AutoSturges, ..Default::default() }),
            AnalysisKind::FrequencyDistribution(FrequencyDistributionSpec { binning_rule: FrequencyBinningRule::AutoScott, ..Default::default() }),
        ),
        (
            "FrequencyDistributionSpec::output_mode",
            "col-1",
            AnalysisKind::FrequencyDistribution(FrequencyDistributionSpec { output_mode: FrequencyOutputMode::Counts, ..Default::default() }),
            AnalysisKind::FrequencyDistribution(FrequencyDistributionSpec { output_mode: FrequencyOutputMode::Percentages, ..Default::default() }),
        ),
        (
            "FrequencyDistributionSpec::overlay_gaussian",
            "col-1",
            AnalysisKind::FrequencyDistribution(FrequencyDistributionSpec { overlay_gaussian: false, ..Default::default() }),
            AnalysisKind::FrequencyDistribution(FrequencyDistributionSpec { overlay_gaussian: true, ..Default::default() }),
        ),
        (
            "FrequencyDistributionSpec::create_histogram_graph",
            "col-1",
            AnalysisKind::FrequencyDistribution(FrequencyDistributionSpec { create_histogram_graph: false, ..Default::default() }),
            AnalysisKind::FrequencyDistribution(FrequencyDistributionSpec { create_histogram_graph: true, ..Default::default() }),
        ),
        // RowStatisticsSpec
        (
            "RowStatisticsSpec::summary",
            "grp-1",
            AnalysisKind::RowStatistics(RowStatisticsSpec { summary: RowSummaryKind::MeanSd, ..Default::default() }),
            AnalysisKind::RowStatistics(RowStatisticsSpec { summary: RowSummaryKind::MedianQuartiles, ..Default::default() }),
        ),
        // FractionOfTotalSpec
        (
            "FractionOfTotalSpec::denominator",
            "grp-1",
            AnalysisKind::FractionOfTotal(FractionOfTotalSpec { denominator: FractionDenominator::RowTotal, ..Default::default() }),
            AnalysisKind::FractionOfTotal(FractionOfTotalSpec { denominator: FractionDenominator::GrandTotal, ..Default::default() }),
        ),
        (
            "FractionOfTotalSpec::output_percent",
            "grp-1",
            AnalysisKind::FractionOfTotal(FractionOfTotalSpec { output_percent: false, ..Default::default() }),
            AnalysisKind::FractionOfTotal(FractionOfTotalSpec { output_percent: true, ..Default::default() }),
        ),
        (
            "FractionOfTotalSpec::ci_method",
            "grp-1",
            AnalysisKind::FractionOfTotal(FractionOfTotalSpec { ci_method: ProportionCiMethod::None, ..Default::default() }),
            AnalysisKind::FractionOfTotal(FractionOfTotalSpec { ci_method: ProportionCiMethod::Wilson, ..Default::default() }),
        ),
        // PValueStackSpec
        (
            "PValueStackSpec::method",
            "col-pval",
            AnalysisKind::PValueStack(PValueStackSpec { method: PValueStackMethod::Bonferroni, ..Default::default() }),
            AnalysisKind::PValueStack(PValueStackSpec { method: PValueStackMethod::HolmBonferroni, ..Default::default() }),
        ),
        // RocSpec
        (
            "RocSpec::ci_method",
            "col-roc",
            AnalysisKind::RocCurve(RocSpec {
                ci_method: RocCiMethod::DeLong,
                evaluation_scope: Some(RocEvaluationScope::ExternalValidation),
                prespecified_cutpoint: None,
                ..RocSpec::default()
            }),
            AnalysisKind::RocCurve(RocSpec {
                ci_method: RocCiMethod::HanleyMcNeil,
                evaluation_scope: Some(RocEvaluationScope::ExternalValidation),
                prespecified_cutpoint: None,
                ..RocSpec::default()
            }),
        ),
        // GlmSpec
        (
            "GlmSpec::compute_vif",
            "mv-1",
            AnalysisKind::GeneralizedLinearModel(GlmSpec {
                family: GlmFamily::Linear,
                response_column: 0,
                predictor_columns: vec![1, 2],
                compute_vif: false,
                ..Default::default()
            }),
            AnalysisKind::GeneralizedLinearModel(GlmSpec {
                family: GlmFamily::Linear,
                response_column: 0,
                predictor_columns: vec![1, 2],
                compute_vif: true,
                ..Default::default()
            }),
        ),
        (
            "GlmSpec::emit_influence_diagnostics",
            "mv-1",
            AnalysisKind::GeneralizedLinearModel(GlmSpec {
                family: GlmFamily::Linear,
                response_column: 0,
                predictor_columns: vec![1, 2],
                emit_influence_diagnostics: false,
                ..Default::default()
            }),
            AnalysisKind::GeneralizedLinearModel(GlmSpec {
                family: GlmFamily::Linear,
                response_column: 0,
                predictor_columns: vec![1, 2],
                emit_influence_diagnostics: true,
                ..Default::default()
            }),
        ),
        (
            "GlmSpec::ci_method",
            "mv-1",
            AnalysisKind::GeneralizedLinearModel(GlmSpec {
                family: GlmFamily::Poisson,
                response_column: 7,
                predictor_columns: vec![2],
                ci_method: RegressionCiMethod::Wald,
                ..Default::default()
            }),
            AnalysisKind::GeneralizedLinearModel(GlmSpec {
                family: GlmFamily::Poisson,
                response_column: 7,
                predictor_columns: vec![2],
                ci_method: RegressionCiMethod::ProfileLikelihood,
                ..Default::default()
            }),
        ),
        (
            "GlmSpec::dispersion_mode",
            "mv-1",
            AnalysisKind::GeneralizedLinearModel(GlmSpec {
                family: GlmFamily::Poisson,
                response_column: 7,
                predictor_columns: vec![2],
                dispersion_mode: GlmDispersionMode::Canonical,
                ..Default::default()
            }),
            AnalysisKind::GeneralizedLinearModel(GlmSpec {
                family: GlmFamily::Poisson,
                response_column: 7,
                predictor_columns: vec![2],
                dispersion_mode: GlmDispersionMode::QuasiPoisson,
                ..Default::default()
            }),
        ),
        // AncovaSpec
        (
            "AncovaSpec::test_homogeneity_of_slopes",
            "mv-1",
            AnalysisKind::Ancova(AncovaSpec {
                response_column: 0,
                group_column: 1,
                covariate_columns: vec![2],
                test_homogeneity_of_slopes: false,
                ..Default::default()
            }),
            AnalysisKind::Ancova(AncovaSpec {
                response_column: 0,
                group_column: 1,
                covariate_columns: vec![2],
                test_homogeneity_of_slopes: true,
                ..Default::default()
            }),
        ),
        (
            "AncovaSpec::compute_effect_sizes",
            "mv-1",
            AnalysisKind::Ancova(AncovaSpec {
                response_column: 0,
                group_column: 1,
                covariate_columns: vec![2],
                compute_effect_sizes: false,
                ..Default::default()
            }),
            AnalysisKind::Ancova(AncovaSpec {
                response_column: 0,
                group_column: 1,
                covariate_columns: vec![2],
                compute_effect_sizes: true,
                ..Default::default()
            }),
        ),
        // CompetingRisksSpec
        (
            "CompetingRisksSpec::log_log_ci",
            "mv-1",
            AnalysisKind::CompetingRisks(CompetingRisksSpec {
                time_column: Some(3),
                status_column: Some(4),
                group_column: Some(1),
                log_log_ci: false,
                ..Default::default()
            }),
            AnalysisKind::CompetingRisks(CompetingRisksSpec {
                time_column: Some(3),
                status_column: Some(4),
                group_column: Some(1),
                log_log_ci: true,
                ..Default::default()
            }),
        ),
        // CmhSpec
        (
            "CmhSpec::continuity_correction",
            "mv-1",
            AnalysisKind::CochranMantelHaenszel(CmhSpec {
                stratum_column: Some(5),
                exposure_column: Some(1),
                outcome_column: Some(6),
                continuity_correction: false,
                ..Default::default()
            }),
            AnalysisKind::CochranMantelHaenszel(CmhSpec {
                stratum_column: Some(5),
                exposure_column: Some(1),
                outcome_column: Some(6),
                continuity_correction: true,
                ..Default::default()
            }),
        ),
        // PowerAnalysisSpec
        (
            "PowerAnalysisSpec::solve_target",
            "col-1",
            AnalysisKind::PowerAnalysis(PowerAnalysisSpec {
                solve_target: PowerSolveTarget::SampleSize,
                effect: PowerEffectSpec::Standardized(0.5),
                target_power: Some(0.80),
                ..Default::default()
            }),
            AnalysisKind::PowerAnalysis(PowerAnalysisSpec {
                solve_target: PowerSolveTarget::Power,
                effect: PowerEffectSpec::Standardized(0.5),
                sample_size: Some(30.0),
                target_power: None,
                ..Default::default()
            }),
        ),
        (
            "PowerAnalysisSpec::tail_mode",
            "col-1",
            AnalysisKind::PowerAnalysis(PowerAnalysisSpec {
                tail_mode: PowerTailMode::TwoSided,
                effect: PowerEffectSpec::Standardized(0.5),
                ..Default::default()
            }),
            AnalysisKind::PowerAnalysis(PowerAnalysisSpec {
                tail_mode: PowerTailMode::OneSided(PowerOneSidedDirection::Greater),
                effect: PowerEffectSpec::Standardized(0.5),
                ..Default::default()
            }),
        ),
    ];

    for (knob_name, source_id, kind_a, kind_b) in cases {
        let (spec_a, fp_a) = run_spec_and_fingerprint(&base, source_id, kind_a, |_| {})?;
        let (spec_b, fp_b) = run_spec_and_fingerprint(&base, source_id, kind_b, |_| {})?;
        assert_ne!(spec_a, spec_b, "toggling `{knob_name}` did not change stored AnalysisSpec");
        if !display_only_allowlist.contains(knob_name) {
            assert_ne!(fp_a, fp_b, "toggling non-display knob `{knob_name}` produced identical ResultSheet output (suspected dead option)");
        }
    }

    // Top-level AnalysisSpec::p_value_format knob
    let (spec_fmt_a, fp_fmt_a) = run_spec_and_fingerprint(&base, "col-2g", AnalysisKind::TwoGroupComparison(TwoGroupSpec::default()), |s| {
        s.p_value_format = PValueFormat::FourDecimal
    })?;
    let (spec_fmt_b, fp_fmt_b) = run_spec_and_fingerprint(&base, "col-2g", AnalysisKind::TwoGroupComparison(TwoGroupSpec::default()), |s| {
        s.p_value_format = PValueFormat::Apa
    })?;
    assert_ne!(spec_fmt_a, spec_fmt_b, "toggling `AnalysisSpec::p_value_format` did not change AnalysisSpec");
    assert_ne!(fp_fmt_a, fp_fmt_b, "toggling `AnalysisSpec::p_value_format` did not change ResultSheet");

    Ok(())
}
