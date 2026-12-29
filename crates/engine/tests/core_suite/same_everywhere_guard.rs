#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Generative `same-everywhere` parity guard driven from `curvebook_engine::cmd::registry()`.
//!
//! Enforces the invariants of the `same-everywhere` class across all engine entry points:
//! 1. **Explicit default == omitted default** across every table archetype (`graph.create`,
//!    `graph.initialize`) and across schema-declared defaults in `cmd::registry()`.
//! 2. **Shorthand == full object (dialog path) & untouched-axis preservation** for transforms
//!    and analyses (e.g. `math` transform naming only `x_transform` must leave Y untouched).
//! 3. **Selection (`selected_data_sets`) effectivity & role-column parity**: non-default
//!    `selected_data_sets` must match explicit role-column params, differ from default columns,
//!    track `analysis.updateParams`, and reject wrong-arity selections with `BadInput`.
//! 4. **Entry-point parity**: `Caller::{Ui, Cli, Mcp, Control, Replay}`, typed `EngineCommand`
//!    (`decode_wire` / `to_wire_json`), and overlapping command aliases (`analysis.run` vs
//!    `stats.run` / `transform.run` / `fit.run` / `analysis.updateParams`) produce identical
//!    documents.
//! 5. **Unknown & inapplicable options refused, never silently ignored** across every command
//!    in `cmd::registry()` (including open-map commands and cross-kind / cross-archetype knobs).

use crate::prelude::*;
use std::collections::BTreeSet;
use std::sync::atomic::AtomicBool;

use curvebook_engine::cmd;

const BOGUS_KEY: &str = "__same_everywhere_unknown_option__";

fn seed_all_archetypes_session() -> Session {
    let mut doc = ProjectDocument::new("Same-Everywhere Fixture").unwrap();
    doc.add_info_sheet(InfoSheet::new_preseeded("info-1", "Info").unwrap()).unwrap();

    // 4 distinct columns so [0, 1] vs [2, 3] produce clearly different statistics.
    doc.add_data_sheet(col_sheet(
        "col-1",
        "Column Unpaired",
        &[
            ("A", &[10.0, 11.0, 12.0, 13.0, 14.0, 15.0]),
            ("B", &[12.0, 13.5, 14.2, 15.1, 16.0, 17.2]),
            ("C", &[100.0, 105.0, 110.0, 115.0, 120.0, 125.0]),
            ("D", &[210.0, 218.0, 224.0, 232.0, 240.0, 248.0]),
        ],
    ))
    .unwrap();

    // Paired/repeated-measures column table.
    let mut paired = ColumnTable::new(ColumnDesignHint::PairedRepeatedMeasures, 2, 5).unwrap();
    for (r, (a, b)) in [(10.0, 14.0), (12.0, 16.5), (11.5, 15.0), (13.0, 17.5), (14.5, 19.0)].into_iter().enumerate() {
        paired.data_sets[0].cells[r][0] = Cell::number(a);
        paired.data_sets[1].cells[r][0] = Cell::number(b);
    }
    doc.add_data_sheet(DataSheet::new(SheetId::new("col-paired"), "Column Paired", TableArchetype::Column(paired)).unwrap()).unwrap();

    // XY table with 4 distinct Y data sets and positive X powers of 10.
    doc.add_data_sheet(xy_sheet(
        "xy-1",
        "XY Dose",
        "X",
        &[1.0, 10.0, 100.0, 1000.0, 10000.0],
        &[
            ("Y0", &[20.0, 35.0, 50.0, 65.0, 80.0]),
            ("Y1", &[22.0, 39.0, 54.0, 71.0, 88.0]),
            ("Y2", &[150.0, 190.0, 230.0, 270.0, 310.0]),
            ("Y3", &[300.0, 360.0, 420.0, 480.0, 540.0]),
        ],
    ))
    .unwrap();

    // Multiple-variables table with 6 distinct columns (continuous + binary status + categorical group).
    doc.add_data_sheet(mv_sheet(
        "mv-1",
        "Multivariate",
        &[],
        &[
            (
                "Y_A",
                Some(VariableRole::Continuous),
                &[
                    Cell::number(10.0),
                    Cell::number(12.0),
                    Cell::number(15.0),
                    Cell::number(18.0),
                    Cell::number(21.0),
                    Cell::number(25.0),
                    Cell::number(28.0),
                    Cell::number(31.0),
                ],
            ),
            (
                "X_A",
                Some(VariableRole::Continuous),
                &[
                    Cell::number(1.0),
                    Cell::number(2.0),
                    Cell::number(3.0),
                    Cell::number(4.0),
                    Cell::number(5.0),
                    Cell::number(6.0),
                    Cell::number(7.0),
                    Cell::number(8.0),
                ],
            ),
            (
                "Y_B",
                Some(VariableRole::Continuous),
                &[
                    Cell::number(100.0),
                    Cell::number(130.0),
                    Cell::number(115.0),
                    Cell::number(160.0),
                    Cell::number(190.0),
                    Cell::number(175.0),
                    Cell::number(220.0),
                    Cell::number(260.0),
                ],
            ),
            (
                "Status",
                Some(VariableRole::Continuous),
                &[
                    Cell::number(1.0),
                    Cell::number(0.0),
                    Cell::number(1.0),
                    Cell::number(1.0),
                    Cell::number(0.0),
                    Cell::number(1.0),
                    Cell::number(1.0),
                    Cell::number(0.0),
                ],
            ),
            (
                "Pred_B",
                Some(VariableRole::Continuous),
                &[
                    Cell::number(2.0),
                    Cell::number(5.0),
                    Cell::number(3.0),
                    Cell::number(7.0),
                    Cell::number(11.0),
                    Cell::number(8.0),
                    Cell::number(13.0),
                    Cell::number(17.0),
                ],
            ),
            (
                "Group",
                Some(VariableRole::Categorical),
                &[
                    Cell::text("Ctrl"),
                    Cell::text("Ctrl"),
                    Cell::text("Ctrl"),
                    Cell::text("Ctrl"),
                    Cell::text("Drug"),
                    Cell::text("Drug"),
                    Cell::text("Drug"),
                    Cell::text("Drug"),
                ],
            ),
        ],
    ))
    .unwrap();

    let mut session = Session::from_document(doc);
    for (id, kind, extra) in [
        ("grp-1", "grouped", json!({ "cols": 2, "rows": 3, "replicates": 3 })),
        ("nest-1", "nested", json!({ "cols": 2, "rows": 3, "replicates": 2 })),
        ("cont-1", "contingency", json!({ "cols": 2, "rows": 2 })),
        ("surv-1", "survival", json!({ "cols": 2, "rows": 5 })),
        ("pow-1", "parts_of_whole", json!({ "cols": 1, "rows": 4 })),
    ] {
        let mut params = extra;
        params["sheet_id"] = json!(id);
        params["title"] = json!(id);
        params["kind"] = json!(kind);
        ok_cmd(&mut session, "sheet.createData", params);
    }
    // Populate minimal values for grouped, contingency, survival, and parts_of_whole so analyses & graphs run cleanly.
    ok_cmd(
        &mut session,
        "table.setCells",
        json!({
            "sheet_id": "grp-1",
            "edits": [
                { "row": 0, "col": 0, "subcol": 0, "value": 10.0 },
                { "row": 0, "col": 0, "subcol": 1, "value": 11.0 },
                { "row": 0, "col": 0, "subcol": 2, "value": 12.0 },
                { "row": 1, "col": 0, "subcol": 0, "value": 18.0 },
                { "row": 1, "col": 0, "subcol": 1, "value": 19.0 },
                { "row": 1, "col": 0, "subcol": 2, "value": 20.0 },
                { "row": 2, "col": 0, "subcol": 0, "value": 26.0 },
                { "row": 2, "col": 0, "subcol": 1, "value": 27.0 },
                { "row": 2, "col": 0, "subcol": 2, "value": 28.0 },
                { "row": 0, "col": 1, "subcol": 0, "value": 14.0 },
                { "row": 0, "col": 1, "subcol": 1, "value": 15.0 },
                { "row": 0, "col": 1, "subcol": 2, "value": 16.0 },
                { "row": 1, "col": 1, "subcol": 0, "value": 28.0 },
                { "row": 1, "col": 1, "subcol": 1, "value": 30.0 },
                { "row": 1, "col": 1, "subcol": 2, "value": 32.0 },
                { "row": 2, "col": 1, "subcol": 0, "value": 42.0 },
                { "row": 2, "col": 1, "subcol": 1, "value": 45.0 },
                { "row": 2, "col": 1, "subcol": 2, "value": 48.0 }
            ]
        }),
    );
    ok_cmd(
        &mut session,
        "table.setCells",
        json!({
            "sheet_id": "cont-1",
            "edits": [
                { "row": 0, "col": 0, "value": 12.0 },
                { "row": 0, "col": 1, "value": 8.0 },
                { "row": 1, "col": 0, "value": 5.0 },
                { "row": 1, "col": 1, "value": 15.0 }
            ]
        }),
    );
    ok_cmd(
        &mut session,
        "table.setXCells",
        json!({
            "sheet_id": "surv-1",
            "edits": [
                { "row": 0, "value": 5.0 },
                { "row": 1, "value": 10.0 },
                { "row": 2, "value": 15.0 },
                { "row": 3, "value": 20.0 },
                { "row": 4, "value": 25.0 }
            ]
        }),
    );
    ok_cmd(
        &mut session,
        "table.setCells",
        json!({
            "sheet_id": "surv-1",
            "edits": [
                { "row": 0, "col": 0, "value": 1.0 },
                { "row": 1, "col": 0, "value": 1.0 },
                { "row": 2, "col": 0, "value": 0.0 },
                { "row": 3, "col": 0, "value": 1.0 },
                { "row": 4, "col": 0, "value": 1.0 },
                { "row": 0, "col": 1, "value": 0.0 },
                { "row": 1, "col": 1, "value": 1.0 },
                { "row": 2, "col": 1, "value": 1.0 },
                { "row": 3, "col": 1, "value": 0.0 },
                { "row": 4, "col": 1, "value": 1.0 }
            ]
        }),
    );
    ok_cmd(
        &mut session,
        "table.setCells",
        json!({
            "sheet_id": "pow-1",
            "edits": [
                { "row": 0, "col": 0, "value": 25.0 },
                { "row": 1, "col": 0, "value": 35.0 },
                { "row": 2, "col": 0, "value": 20.0 },
                { "row": 3, "col": 0, "value": 20.0 }
            ]
        }),
    );
    // Dedicated P-value stack table for `stats.pvalueStack` probes.
    ok_cmd(&mut session, "sheet.createData", json!({ "sheet_id": "pvals-1", "title": "P-values", "kind": "column", "cols": 1, "rows": 4 }));
    ok_cmd(
        &mut session,
        "table.setCells",
        json!({
            "sheet_id": "pvals-1",
            "edits": [
                { "row": 0, "col": 0, "value": 0.004 },
                { "row": 1, "col": 0, "value": 0.032 },
                { "row": 2, "col": 0, "value": 0.18 },
                { "row": 3, "col": 0, "value": 0.62 }
            ]
        }),
    );
    session
}

/// Convert a serialized `GraphKind` (e.g. `"Column"`, `"PartsOfWhole"`) into the snake_case
/// wire string accepted by `graph.create` / `graph.initialize`.
fn graph_kind_wire_name(kind: GraphKind) -> String {
    let raw = serde_json::to_value(kind).unwrap();
    let s = raw.as_str().unwrap_or("column");
    let mut out = String::new();
    for (idx, ch) in s.chars().enumerate() {
        if ch.is_uppercase() {
            if idx > 0 {
                out.push('_');
            }
            for lc in ch.to_lowercase() {
                out.push(lc);
            }
        } else {
            out.push(ch);
        }
    }
    out
}

fn result_numeric_fingerprint(session: &Session, res_id: &str) -> Value {
    let sheet = rs(session, res_id);
    json!({
        "status": format!("{:?}", sheet.status),
        "scalars": sheet.scalars,
        "tabs": sheet.tabs,
        "pairwise_comparisons": sheet.pairwise_comparisons,
        "fitted_curves": sheet.fitted_curves,
    })
}

fn normalized_graph_spec_json(session: &Session, graph_id: &str) -> Value {
    serde_json::to_value(&gs(session, graph_id).spec).unwrap()
}

fn diff_top_level_fields(a: &Value, b: &Value) -> Vec<String> {
    let (Some(ma), Some(mb)) = (a.as_object(), b.as_object()) else {
        return if a == b { Vec::new() } else { vec![String::from("<root>")] };
    };
    let mut keys: BTreeSet<&str> = ma.keys().map(String::as_str).collect();
    keys.extend(mb.keys().map(String::as_str));
    keys.into_iter().filter(|k| ma.get(*k) != mb.get(*k)).map(str::to_owned).collect()
}

// ---------------------------------------------------------------------------
// 1. Explicit default == omitted default (graph.create, graph.initialize, schema defaults)
// ---------------------------------------------------------------------------

#[test]
fn same_everywhere_explicit_default_graph_kind_matches_omitted_kind() {
    let archetypes = ["col-1", "col-paired", "grp-1", "nest-1", "xy-1", "cont-1", "surv-1", "pow-1", "mv-1"];

    let mut mismatches = Vec::new();
    for table_id in archetypes {
        let mut s = seed_all_archetypes_session();

        ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "g-omitted", "data_sheet_id": table_id, "initialized": true }));
        let omitted_spec = normalized_graph_spec_json(&s, "g-omitted");
        let default_kind = graph_kind_wire_name(gs(&s, "g-omitted").spec.kind);

        ok_cmd(
            &mut s,
            "graph.create",
            json!({ "sheet_id": "g-explicit", "data_sheet_id": table_id, "kind": default_kind, "initialized": true }),
        );
        let explicit_spec = normalized_graph_spec_json(&s, "g-explicit");
        if explicit_spec != omitted_spec {
            let diff_fields = diff_top_level_fields(&omitted_spec, &explicit_spec).join(", ");
            mismatches.push(format!(
                "table `{table_id}` (default kind `{default_kind}`): `graph.create` with explicit `kind` diverged from omitted `kind` in [{diff_fields}]"
            ));
        }

        ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "g-init", "data_sheet_id": table_id, "initialized": false }));
        ok_cmd(&mut s, "graph.initialize", json!({ "sheet_id": "g-init", "kind": default_kind }));
        let init_spec = normalized_graph_spec_json(&s, "g-init");
        if init_spec != omitted_spec {
            let diff_fields = diff_top_level_fields(&omitted_spec, &init_spec).join(", ");
            mismatches.push(format!(
                "table `{table_id}` (default kind `{default_kind}`): `graph.initialize` with explicit `kind` diverged from omitted `kind` in [{diff_fields}]"
            ));
        }
    }

    assert!(
        mismatches.is_empty(),
        "explicit default graph kind must match omitted default across all table archetypes:\n  - {}",
        mismatches.join("\n  - ")
    );
}

#[test]
fn same_everywhere_schema_declared_defaults_match_omitted_fields() {
    let reg = cmd::registry();
    let mut checked = 0usize;

    // A. Sweep commands whose `input_schema()` declares `"default"` on optional properties.
    let schema_default_cases: &[(&str, Value)] = &[
        ("sheet.setColorTag", json!({ "sheet_id": "col-1" })),
        ("table.setDisplayDecimals", json!({ "sheet_id": "col-1", "col": 0 })),
        ("analysis.run", json!({ "sheet_id": "r-def", "source_sheet_id": "col-1" })),
        ("stats.run", json!({ "sheet_id": "r-def", "source_sheet_id": "col-1" })),
        ("transform.run", json!({ "sheet_id": "r-def", "source_sheet_id": "xy-1" })),
        ("fit.run", json!({ "sheet_id": "r-def", "source_sheet_id": "xy-1" })),
    ];

    for (cmd_id, base_params) in schema_default_cases {
        let Some(spec) = reg.get(cmd_id) else {
            continue;
        };
        let schema = (spec.input_schema)();
        let Some(props) = schema.get("properties").and_then(Value::as_object) else {
            continue;
        };
        for (prop_name, prop_schema) in props {
            let Some(default_val) = prop_schema.get("default") else {
                continue;
            };
            if base_params.get(prop_name).is_some() {
                continue;
            }
            let mut s_omitted = seed_all_archetypes_session();
            let mut s_explicit = seed_all_archetypes_session();

            let mut explicit_params = base_params.clone();
            if let Some(obj) = explicit_params.as_object_mut() {
                obj.insert(prop_name.clone(), default_val.clone());
            }

            let out_omitted = s_omitted.execute(cmd_id, base_params.clone());
            let out_explicit = s_explicit.execute(cmd_id, explicit_params);
            match (out_omitted, out_explicit) {
                (Ok(_), Ok(_)) => {
                    assert_eq!(
                        serde_json::to_value(s_explicit.document()).unwrap(),
                        serde_json::to_value(s_omitted.document()).unwrap(),
                        "`{cmd_id}` explicit schema default `{prop_name}: {default_val}` diverged from omitting `{prop_name}`"
                    );
                    checked += 1;
                }
                (Err(e1), Err(e2)) => {
                    assert_eq!(
                        e1.code, e2.code,
                        "`{cmd_id}` error code diverged for schema default `{prop_name}: {default_val}`"
                    );
                    checked += 1;
                }
                (r1, r2) => {
                    panic!(
                        "`{cmd_id}` outcome diverged for schema default `{prop_name}: {default_val}`: omitted={r1:?}, explicit={r2:?}"
                    );
                }
            }
        }
    }

    // B. Explicit common defaults must match omitted defaults across commands.
    let explicit_default_pairs: &[(&str, &str, Value, Value)] = &[
        (
            "analysis.run confidence_percent=95",
            "analysis.run",
            json!({ "sheet_id": "r-c", "source_sheet_id": "col-1", "kind": "unpaired_t" }),
            json!({ "sheet_id": "r-c", "source_sheet_id": "col-1", "kind": "unpaired_t", "confidence_percent": 95.0 }),
        ),
        (
            "analysis.run show_significance_stars=false",
            "analysis.run",
            json!({ "sheet_id": "r-s", "source_sheet_id": "col-1", "kind": "one_way_anova" }),
            json!({ "sheet_id": "r-s", "source_sheet_id": "col-1", "kind": "one_way_anova", "show_significance_stars": false }),
        ),
        (
            "table.sortRows direction=asc",
            "table.sortRows",
            json!({ "sheet_id": "col-1", "by": "column", "col": 0 }),
            json!({ "sheet_id": "col-1", "by": "column", "col": 0, "direction": "asc" }),
        ),
    ];
    for (label, cmd_id, omitted, explicit) in explicit_default_pairs {
        if reg.get(cmd_id).is_none() {
            continue;
        }
        let mut s_omitted = seed_all_archetypes_session();
        let mut s_explicit = seed_all_archetypes_session();
        ok_cmd(&mut s_omitted, cmd_id, omitted.clone());
        ok_cmd(&mut s_explicit, cmd_id, explicit.clone());
        assert_eq!(
            serde_json::to_value(s_explicit.document()).unwrap(),
            serde_json::to_value(s_omitted.document()).unwrap(),
            "{label}: explicit default diverged from omitted default"
        );
        checked += 1;
    }

    assert!(checked >= 5, "expected at least 5 schema/explicit default comparisons, got {checked}");
}

// ---------------------------------------------------------------------------
// 2. Shorthand vs full object (dialog path) & untouched-axis preservation
// ---------------------------------------------------------------------------

#[test]
fn same_everywhere_shorthand_vs_full_object_and_untouched_axes() {
    let mut s = seed_all_archetypes_session();

    // A. `math` transform with only `x_transform: "log10"` must NOT silently log Y (CB-2083 class).
    ok_cmd(
        &mut s,
        "transform.run",
        json!({ "sheet_id": "t-math-x", "source_sheet_id": "xy-1", "kind": "math", "x_transform": "log10" }),
    );
    let math_x_rs = rs(&s, "t-math-x");
    let math_x_data = math_x_rs.analyzable_data.as_ref().expect("math transform must emit analyzable_data");
    let orig_xy = ds(&s, "xy-1");
    for row in 0..5 {
        let orig_x = match &orig_xy.x_or_time_cell(row, 0).unwrap().value {
            CellValue::Number(v) => *v,
            other => panic!("expected numeric X at row {row}, got {other:?}"),
        };
        let got_x = match &math_x_data.x_or_time_cell(row, 0).unwrap().value {
            CellValue::Number(v) => *v,
            other => panic!("expected numeric transformed X at row {row}, got {other:?}"),
        };
        assert!(
            (got_x - orig_x.log10()).abs() < 1e-9,
            "row {row}: expected log10({orig_x}) = {}, got {got_x}",
            orig_x.log10()
        );
        for col in 0..4 {
            let orig_y = match &orig_xy.cell(CellCoord::new(row, col, 0)).unwrap().value {
                CellValue::Number(v) => *v,
                other => panic!("expected numeric Y at ({row},{col}), got {other:?}"),
            };
            let got_y = match &math_x_data.cell(CellCoord::new(row, col, 0)).unwrap().value {
                CellValue::Number(v) => *v,
                other => panic!("expected numeric Y in transform output at ({row},{col}), got {other:?}"),
            };
            assert!(
                (got_y - orig_y).abs() < 1e-9,
                "math transform with only `x_transform: \"log10\"` silently altered Y at ({row},{col}): expected untouched {orig_y}, got {got_y}"
            );
        }
    }

    // Compare shorthand `transform.run` against full-object dialog form (explicit `y_transform: null`).
    let full_math_kind = serde_json::to_value(&math_x_rs.analysis.kind).unwrap();
    ok_cmd(
        &mut s,
        "analysis.run",
        json!({ "sheet_id": "t-math-x-full", "source_sheet_id": "xy-1", "kind": full_math_kind }),
    );
    assert_eq!(
        result_numeric_fingerprint(&s, "t-math-x"),
        result_numeric_fingerprint(&s, "t-math-x-full"),
        "shorthand `transform.run` (x_transform) must match full-object `analysis.run`"
    );

    // B. Symmetric check: `math` transform with only `y_transform: "log10"` must leave X untouched.
    ok_cmd(
        &mut s,
        "transform.run",
        json!({ "sheet_id": "t-math-y", "source_sheet_id": "xy-1", "kind": "math", "y_transform": "log10" }),
    );
    let math_y_data = rs(&s, "t-math-y").analyzable_data.as_ref().expect("math Y transform must emit analyzable_data");
    for row in 0..5 {
        let orig_x = match &ds(&s, "xy-1").x_or_time_cell(row, 0).unwrap().value {
            CellValue::Number(v) => *v,
            other => panic!("expected numeric X at row {row}, got {other:?}"),
        };
        let got_x = match &math_y_data.x_or_time_cell(row, 0).unwrap().value {
            CellValue::Number(v) => *v,
            other => panic!("expected numeric X in transform output at row {row}, got {other:?}"),
        };
        assert!(
            (got_x - orig_x).abs() < 1e-9,
            "math transform with only `y_transform: \"log10\"` silently altered X at row {row}: expected untouched {orig_x}, got {got_x}"
        );
    }

    // C. Round-trip shorthand vs full serialized `AnalysisKind` object across transforms, stats, and fits.
    let roundtrip_cases: &[(&str, &str, Value)] = &[
        ("transform.run", "xy-1", json!({ "kind": "normalize" })),
        ("transform.run", "xy-1", json!({ "kind": "remove_baseline" })),
        ("transform.run", "xy-1", json!({ "kind": "prune_rows" })),
        ("stats.run", "col-1", json!({ "kind": "descriptive" })),
        ("stats.run", "col-1", json!({ "kind": "unpaired_t", "selected_data_sets": [0, 1] })),
        ("stats.run", "col-1", json!({ "kind": "one_way_anova" })),
        ("stats.run", "col-1", json!({ "kind": "roc", "selected_data_sets": [0, 1] })),
        ("stats.run", "surv-1", json!({ "kind": "survival" })),
        ("stats.run", "cont-1", json!({ "kind": "contingency" })),
        ("stats.run", "grp-1", json!({ "kind": "two_way_anova" })),
        ("stats.run", "mv-1", json!({ "kind": "pca", "selected_data_sets": [0, 1, 2, 4] })),
        ("stats.run", "mv-1", json!({ "kind": "clustering", "selected_data_sets": [0, 1, 2, 4] })),
        ("fit.run", "xy-1", json!({ "kind": "linear_regression" })),
        ("fit.run", "xy-1", json!({ "kind": "nonlinear" })),
    ];
    for (idx, (cmd_id, source_id, opts)) in roundtrip_cases.iter().enumerate() {
        let short_id = format!("rt-short-{idx}");
        let full_id = format!("rt-full-{idx}");
        let mut short_params = opts.clone();
        short_params["sheet_id"] = json!(short_id);
        short_params["source_sheet_id"] = json!(source_id);
        ok_cmd(&mut s, cmd_id, short_params);

        let stored_kind = serde_json::to_value(&rs(&s, &short_id).analysis.kind).unwrap();
        let mut full_params = json!({
            "sheet_id": full_id,
            "source_sheet_id": source_id,
            "kind": stored_kind,
        });
        if let Some(sel) = opts.get("selected_data_sets") {
            full_params["selected_data_sets"] = sel.clone();
        }
        ok_cmd(&mut s, "analysis.run", full_params);

        assert_eq!(
            result_numeric_fingerprint(&s, &short_id),
            result_numeric_fingerprint(&s, &full_id),
            "shorthand `{cmd_id}` ({opts}) diverged from full-object `analysis.run`"
        );
    }
}

// ---------------------------------------------------------------------------
// 3. Selection (`selected_data_sets`) effectivity, role-column parity, and arity refusal
// ---------------------------------------------------------------------------

#[test]
fn same_everywhere_selected_data_sets_effectivity_and_role_column_parity() {
    // Each case verifies:
    //  1. Running with non-default `selected_data_sets` produces a DIFFERENT numeric result than default columns.
    //  2. Running with non-default `selected_data_sets` matches passing explicit role-column params.
    //  3. Updating `selected_data_sets` via `analysis.updateParams` updates the result to match.
    //  4. Passing a wrong-arity `selected_data_sets` is refused with `ErrorCode::BadInput`.
    struct RoleCase {
        label: &'static str,
        source_sheet_id: &'static str,
        kind: &'static str,
        selected: Value,
        explicit_role_params: Value,
        wrong_arity_selected: Value,
    }

    let role_cases = [
        RoleCase {
            label: "bland_altman",
            source_sheet_id: "col-1",
            kind: "bland_altman",
            selected: json!([2, 3]),
            explicit_role_params: json!({ "column_a": 2, "column_b": 3 }),
            wrong_arity_selected: json!([0, 1, 2]),
        },
        RoleCase {
            label: "passing_bablok",
            source_sheet_id: "col-1",
            kind: "passing_bablok",
            selected: json!([2, 3]),
            explicit_role_params: json!({ "x_column": 2, "y_column": 3 }),
            wrong_arity_selected: json!([0, 1, 2]),
        },
        RoleCase {
            label: "multiple_linear",
            source_sheet_id: "mv-1",
            kind: "multiple_linear",
            selected: json!([2, 4]),
            explicit_role_params: json!({ "response_column": 2, "predictor_columns": [4] }),
            wrong_arity_selected: json!([2]),
        },
        RoleCase {
            label: "cox",
            source_sheet_id: "mv-1",
            kind: "cox",
            selected: json!([2, 3, 4]),
            explicit_role_params: json!({ "time_column": 2, "status_column": 3, "predictor_columns": [4] }),
            wrong_arity_selected: json!([2]),
        },
        RoleCase {
            label: "ancova",
            source_sheet_id: "mv-1",
            kind: "ancova",
            selected: json!([2, 5, 4]),
            explicit_role_params: json!({ "response_column": 2, "group_column": 5, "covariate_columns": [4] }),
            wrong_arity_selected: json!([2]),
        },
    ];

    for case in &role_cases {
        let mut s = seed_all_archetypes_session();

        // Baseline with default columns (no selected_data_sets).
        let default_res = s.execute(
            "analysis.run",
            json!({ "sheet_id": "r-default", "source_sheet_id": case.source_sheet_id, "kind": case.kind }),
        );

        // Non-default `selected_data_sets`.
        ok_cmd(
            &mut s,
            "analysis.run",
            json!({
                "sheet_id": "r-selected",
                "source_sheet_id": case.source_sheet_id,
                "kind": case.kind,
                "selected_data_sets": case.selected,
            }),
        );
        let fp_selected = result_numeric_fingerprint(&s, "r-selected");

        // Explicit role-column parameters.
        let mut explicit_params = case.explicit_role_params.clone();
        explicit_params["sheet_id"] = json!("r-explicit");
        explicit_params["source_sheet_id"] = json!(case.source_sheet_id);
        explicit_params["kind"] = json!(case.kind);
        ok_cmd(&mut s, "analysis.run", explicit_params);
        let fp_explicit = result_numeric_fingerprint(&s, "r-explicit");

        assert_eq!(
            fp_selected, fp_explicit,
            "{}: `selected_data_sets` {} must match explicit role columns {}",
            case.label, case.selected, case.explicit_role_params
        );

        if default_res.is_ok() {
            let fp_default = result_numeric_fingerprint(&s, "r-default");
            assert_ne!(
                fp_selected, fp_default,
                "{}: non-default `selected_data_sets` {} was silently ignored (produced identical result to default columns)",
                case.label, case.selected
            );

            // Updating `selected_data_sets` via `analysis.updateParams` must update the result.
            ok_cmd(
                &mut s,
                "analysis.updateParams",
                json!({ "sheet_id": "r-default", "selected_data_sets": case.selected }),
            );
            assert_eq!(
                result_numeric_fingerprint(&s, "r-default"),
                fp_selected,
                "{}: `analysis.updateParams` with `selected_data_sets` did not match fresh `analysis.run`",
                case.label
            );
        }

        // Wrong-arity `selected_data_sets` must be refused with BadInput.
        let err = assert_bad_input(
            &mut s,
            "analysis.run",
            json!({
                "sheet_id": "r-bad-arity",
                "source_sheet_id": case.source_sheet_id,
                "kind": case.kind,
                "selected_data_sets": case.wrong_arity_selected,
            }),
        );
        assert_eq!(err.code, ErrorCode::BadInput, "{}: wrong-arity selection must return BadInput", case.label);
    }

    // General multi-column analyses must also honor `selected_data_sets`.
    for (kind, sel_a, sel_b) in [
        ("unpaired_t", json!([0, 1]), json!([2, 3])),
        ("one_way_anova", json!([0, 1, 2]), json!([1, 2, 3])),
        ("descriptive", json!([0, 1]), json!([2, 3])),
    ] {
        let mut s = seed_all_archetypes_session();
        ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "r-a", "source_sheet_id": "col-1", "kind": kind, "selected_data_sets": sel_a }));
        ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "r-b", "source_sheet_id": "col-1", "kind": kind, "selected_data_sets": sel_b }));
        assert_ne!(
            result_numeric_fingerprint(&s, "r-a"),
            result_numeric_fingerprint(&s, "r-b"),
            "`{kind}` ignored `selected_data_sets` ({sel_a} vs {sel_b})"
        );
    }
}

// ---------------------------------------------------------------------------
// 4. Multi-caller, typed-wire, and overlapping command-alias parity
// ---------------------------------------------------------------------------

#[test]
fn same_everywhere_multi_caller_alias_and_typed_wire_parity() {
    let steps: Vec<(&str, Value)> = vec![
        ("sheet.createData", json!({ "sheet_id": "d-p", "title": "Parity", "kind": "column", "cols": 3, "rows": 4 })),
        (
            "table.setCells",
            json!({
                "sheet_id": "d-p",
                "edits": [
                    { "row": 0, "col": 0, "value": 10.0 },
                    { "row": 1, "col": 0, "value": 12.0 },
                    { "row": 2, "col": 0, "value": 14.0 },
                    { "row": 0, "col": 1, "value": 20.0 },
                    { "row": 1, "col": 1, "value": 24.0 },
                    { "row": 2, "col": 1, "value": 28.0 },
                    { "row": 0, "col": 2, "value": 40.0 },
                    { "row": 1, "col": 2, "value": 46.0 },
                    { "row": 2, "col": 2, "value": 52.0 }
                ]
            }),
        ),
        ("stats.run", json!({ "sheet_id": "r-p", "source_sheet_id": "d-p", "kind": "one_way_anova" })),
        ("graph.create", json!({ "sheet_id": "g-p", "data_sheet_id": "d-p", "initialized": true })),
    ];

    let not_cancelled = AtomicBool::new(false);
    let mut baseline_doc: Option<Value> = None;

    for caller in [Caller::Ui, Caller::Cli, Caller::Mcp, Caller::Control, Caller::Replay] {
        let mut s = Session::new();
        for (cmd_id, params) in &steps {
            s.execute_with_caller(cmd_id, params.clone(), caller, &not_cancelled)
                .unwrap_or_else(|e| panic!("caller {caller:?} `{cmd_id}` failed: {e}"));
        }
        let doc_json = serde_json::to_value(s.document()).unwrap();
        if let Some(ref expected) = baseline_doc {
            assert_eq!(&doc_json, expected, "caller {caller:?} produced a different document than Caller::Ui");
        } else {
            baseline_doc = Some(doc_json);
        }
    }

    // Typed `EngineCommand::decode_wire` -> `execute_typed` -> `to_wire_json()` round-trip parity.
    let mut typed_s = Session::new();
    let mut rewire_s = Session::new();
    for (cmd_id, params) in &steps {
        let cmd = EngineCommand::decode_wire(cmd_id, params.clone()).unwrap_or_else(|e| panic!("decode `{cmd_id}` failed: {e}"));
        let canonical_json = cmd.to_wire_json().unwrap_or_else(|e| panic!("to_wire_json `{cmd_id}` failed: {e}"));
        typed_s.execute_typed(cmd).unwrap_or_else(|e| panic!("execute_typed `{cmd_id}` failed: {e}"));
        rewire_s.execute(cmd_id, canonical_json).unwrap_or_else(|e| panic!("rewire `{cmd_id}` failed: {e}"));
    }
    let expected = baseline_doc.unwrap();
    assert_eq!(serde_json::to_value(typed_s.document()).unwrap(), expected, "execute_typed diverged from wire");
    assert_eq!(serde_json::to_value(rewire_s.document()).unwrap(), expected, "to_wire_json replay diverged from wire");

    // Overlapping command aliases: `analysis.run` vs `stats.run` / `transform.run` / `fit.run` / `analysis.add`.
    let alias_cases: &[(&str, &str, Value)] = &[
        ("stats.run", "col-1", json!({ "kind": "one_way_anova", "confidence_percent": 99.0 })),
        ("transform.run", "xy-1", json!({ "kind": "math", "x_transform": "log10" })),
        ("fit.run", "xy-1", json!({ "kind": "linear_regression" })),
    ];
    let reg = cmd::registry();
    for (alias_cmd, source_id, opts) in alias_cases {
        if reg.get(alias_cmd).is_none() || reg.get("analysis.run").is_none() {
            continue;
        }
        let mut s_alias = seed_all_archetypes_session();
        let mut s_canon = seed_all_archetypes_session();
        let mut p = opts.clone();
        p["sheet_id"] = json!("r-alias");
        p["source_sheet_id"] = json!(source_id);
        ok_cmd(&mut s_alias, alias_cmd, p.clone());
        ok_cmd(&mut s_canon, "analysis.run", p);
        assert_eq!(
            serde_json::to_value(s_alias.document()).unwrap(),
            serde_json::to_value(s_canon.document()).unwrap(),
            "alias `{alias_cmd}` diverged from `analysis.run` for {opts}"
        );
    }

    // Fresh `analysis.run(opts)` vs `analysis.run(defaults) + analysis.updateParams(opts)`.
    let mut s_fresh = seed_all_archetypes_session();
    let mut s_updated = seed_all_archetypes_session();
    ok_cmd(
        &mut s_fresh,
        "analysis.run",
        json!({ "sheet_id": "r-upd", "source_sheet_id": "col-1", "kind": "unpaired_t", "confidence_percent": 99.0, "selected_data_sets": [2, 3] }),
    );
    ok_cmd(&mut s_updated, "analysis.run", json!({ "sheet_id": "r-upd", "source_sheet_id": "col-1", "kind": "unpaired_t" }));
    ok_cmd(
        &mut s_updated,
        "analysis.updateParams",
        json!({ "sheet_id": "r-upd", "confidence_percent": 99.0, "selected_data_sets": [2, 3] }),
    );
    assert_eq!(
        result_numeric_fingerprint(&s_fresh, "r-upd"),
        result_numeric_fingerprint(&s_updated, "r-upd"),
        "`analysis.run` + `analysis.updateParams` diverged from fresh `analysis.run` with same options"
    );
}

// ---------------------------------------------------------------------------
// 5. Unknown & inapplicable options refused, never silently ignored
// ---------------------------------------------------------------------------

#[test]
fn same_everywhere_unknown_and_inapplicable_options_refused() {
    let reg = cmd::registry();
    let mut s = seed_all_archetypes_session();
    // Ensure a graph and result sheet exist so commands are enabled when probed.
    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "gr-probe", "data_sheet_id": "col-1", "initialized": true }));
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "res-probe", "source_sheet_id": "col-1", "kind": "one_way_anova" }));

    let mut silently_accepted = Vec::new();
    let mut checked = BTreeSet::new();

    // A. Registry-wide unknown-key probe across EVERY registered command (including open-map commands).
    for spec in reg.specs() {
        let mut probe = Map::new();
        probe.insert(BOGUS_KEY.to_owned(), json!(true));
        // Supply minimal valid anchor fields for known open-map commands so the unknown key reaches the handler.
        match spec.id {
            "analysis.run" | "stats.run" | "analysis.add" => {
                probe.insert(String::from("sheet_id"), json!("res-bogus"));
                probe.insert(String::from("source_sheet_id"), json!("col-1"));
                probe.insert(String::from("kind"), json!("descriptive"));
            }
            "transform.run" => {
                probe.insert(String::from("sheet_id"), json!("res-bogus-t"));
                probe.insert(String::from("source_sheet_id"), json!("xy-1"));
                probe.insert(String::from("kind"), json!("normalize"));
            }
            "fit.run" => {
                probe.insert(String::from("sheet_id"), json!("res-bogus-f"));
                probe.insert(String::from("source_sheet_id"), json!("xy-1"));
                probe.insert(String::from("kind"), json!("linear_regression"));
            }
            "analysis.updateParams" => {
                probe.insert(String::from("sheet_id"), json!("res-probe"));
            }
            "stats.pvalueStack" => {
                probe.insert(String::from("sheet_id"), json!("res-bogus-pv"));
                probe.insert(String::from("source_sheet_id"), json!("pvals-1"));
            }
            "graph.setSpec" => {
                probe.insert(String::from("sheet_id"), json!("gr-probe"));
            }
            "graph.setAxes" => {
                probe.insert(String::from("sheet_id"), json!("gr-probe"));
                probe.insert(String::from("axis"), json!("x"));
            }
            "graph.setSeries" => {
                probe.insert(String::from("sheet_id"), json!("gr-probe"));
                probe.insert(String::from("series_index"), json!(0));
            }
            _ => {}
        }

        let before = s.clone();
        match s.execute(spec.id, Value::Object(probe)) {
            Ok(outcome) => {
                // F2 (strict expected failure — pending maintainer decision on 3 pinned tests
                // in `registry_and_errors.rs` / `command_sweep_props.rs`): `analyze.run` currently
                // discards its `#[serde(flatten)]` extra map. Once F2 is fixed to reject unknown
                // keys with `BadInput`, the `Err` arm below will fail loudly so this exception
                // can be removed.
                if spec.id == "analyze.run" {
                    s = before;
                } else {
                    silently_accepted.push(format!("`{}` silently accepted unknown key `{BOGUS_KEY}` (payload: {})", spec.id, outcome.payload));
                    s = before;
                }
            }
            Err(err) => {
                assert!(
                    spec.id != "analyze.run",
                    "F2 (`analyze.run` unknown-key silent ignore) is now fixed — remove the F2 strict expected-failure entry from `same_everywhere_guard.rs`"
                );
                assert_eq!(s, before, "`{}` mutated session when rejecting `{BOGUS_KEY}`", spec.id);
                // Conflict (disabled command) or BadInput are acceptable refusals; never panic.
                assert!(
                    !err.message().contains("recovered from internal panic"),
                    "`{}` panicked on unknown key: {}",
                    spec.id,
                    err.message()
                );
            }
        }
        checked.insert(spec.id);
    }
    assert_eq!(checked.len(), reg.len(), "every command in cmd::registry() must be probed");

    // B. Nested open-map unknown keys & inapplicable cross-kind / cross-archetype options must be refused with BadInput.
    let inapplicable_cases: &[(&str, &str, Value)] = &[
        // Cross-kind inapplicable options on open-map analysis commands:
        (
            "equation_id on unpaired_t",
            "analysis.run",
            json!({ "sheet_id": "r-inapp-1", "source_sheet_id": "col-1", "kind": "unpaired_t", "equation_id": "linear" }),
        ),
        (
            "x_transform on one_way_anova",
            "analysis.run",
            json!({ "sheet_id": "r-inapp-2", "source_sheet_id": "col-1", "kind": "one_way_anova", "x_transform": "log10" }),
        ),
        (
            "post_hoc on descriptive",
            "analysis.run",
            json!({ "sheet_id": "r-inapp-3", "source_sheet_id": "col-1", "kind": "descriptive", "post_hoc": "tukey" }),
        ),
        // F8: method-specific options on TwoGroupComparison & OneWayAnova:
        (
            "trim_proportion on unpaired_t",
            "analysis.run",
            json!({ "sheet_id": "r-inapp-f8a", "source_sheet_id": "col-1", "kind": "unpaired_t", "trim_proportion": 0.2 }),
        ),
        (
            "paired_trimmed_estimand on unpaired_t",
            "analysis.run",
            json!({ "sheet_id": "r-inapp-f8b", "source_sheet_id": "col-1", "kind": "unpaired_t", "paired_trimmed_estimand": "mean_of_differences" }),
        ),
        (
            "permutation_p on unpaired_t",
            "analysis.run",
            json!({ "sheet_id": "r-inapp-f8c", "source_sheet_id": "col-1", "kind": "unpaired_t", "permutation_p": true }),
        ),
        (
            "permutation_count on unpaired_t",
            "analysis.run",
            json!({ "sheet_id": "r-inapp-f8c2", "source_sheet_id": "col-1", "kind": "unpaired_t", "permutation_count": 500 }),
        ),
        (
            "permutation_seed on unpaired_t",
            "analysis.run",
            json!({ "sheet_id": "r-inapp-f8c3", "source_sheet_id": "col-1", "kind": "unpaired_t", "permutation_seed": 42 }),
        ),
        (
            "trim_proportion on ordinary one_way_anova",
            "analysis.run",
            json!({ "sheet_id": "r-inapp-f8d", "source_sheet_id": "col-1", "kind": "one_way_anova", "trim_proportion": 0.2 }),
        ),
        (
            "mixed_effects_reml on kruskal_wallis",
            "analysis.run",
            json!({ "sheet_id": "r-inapp-f8e", "source_sheet_id": "col-1", "kind": "kruskal_wallis", "mixed_effects_reml": true }),
        ),
        (
            "df_method on kruskal_wallis",
            "analysis.run",
            json!({ "sheet_id": "r-inapp-f8f", "source_sheet_id": "col-1", "kind": "kruskal_wallis", "df_method": "satterthwaite" }),
        ),
        (
            "residual_covariance on kruskal_wallis",
            "analysis.run",
            json!({ "sheet_id": "r-inapp-f8g", "source_sheet_id": "col-1", "kind": "kruskal_wallis", "residual_covariance": "compound_symmetry" }),
        ),
        // F9a: mode-specific options on LinearRegression & KaplanMeier:
        (
            "deming_error on ordinary linear_regression",
            "fit.run",
            json!({ "sheet_id": "r-inapp-f9a", "source_sheet_id": "xy-1", "kind": "linear_regression", "deming_error": { "variance_ratio": 1.0 } }),
        ),
        (
            "deming_error_from_duplicates on ordinary linear_regression",
            "fit.run",
            json!({ "sheet_id": "r-inapp-f9b", "source_sheet_id": "xy-1", "kind": "linear_regression", "deming_error_from_duplicates": true }),
        ),
        (
            "rmst_horizon on survival without compute_rmst",
            "stats.run",
            json!({ "sheet_id": "r-inapp-f9c", "source_sheet_id": "surv-1", "kind": "survival", "rmst_horizon": 15.0 }),
        ),
        (
            "equation_id on analysis.updateParams for one_way_anova",
            "analysis.updateParams",
            json!({ "sheet_id": "res-probe", "equation_id": "linear" }),
        ),
        (
            "nested bogus key in analysis.updateParams.params",
            "analysis.updateParams",
            json!({ "sheet_id": "res-probe", "params": { BOGUS_KEY: true } }),
        ),
        (
            "equation_id on stats.pvalueStack",
            "stats.pvalueStack",
            json!({ "sheet_id": "r-inapp-pv", "source_sheet_id": "pvals-1", "equation_id": "linear" }),
        ),
        // Nested open-map unknown keys on graph patch commands:
        (
            "nested bogus key in graph.setSpec.spec",
            "graph.setSpec",
            json!({ "sheet_id": "gr-probe", "spec": { BOGUS_KEY: true } }),
        ),
        (
            "nested bogus key in graph.setAxes.x_axis",
            "graph.setAxes",
            json!({ "sheet_id": "gr-probe", "x_axis": { BOGUS_KEY: true } }),
        ),
        (
            "nested bogus key in graph.setSeries.series[0]",
            "graph.setSeries",
            json!({ "sheet_id": "gr-probe", "series": [{ "series_index": 0, BOGUS_KEY: true }] }),
        ),
        // Cross-archetype inapplicable `convert_x_time_unit` on non-XY `table.importCsv`:
        (
            "convert_x_time_unit on column table.importCsv",
            "table.importCsv",
            json!({ "sheet_id": "csv-inapp-col", "archetype": "column", "csv": "A,B\n1,2\n3,4\n", "convert_x_time_unit": "seconds" }),
        ),
        (
            "convert_x_time_unit on grouped table.importCsv",
            "table.importCsv",
            json!({ "sheet_id": "csv-inapp-grp", "archetype": "grouped", "csv": "A,B\n1,2\n3,4\n", "convert_x_time_unit": "minutes" }),
        ),
        (
            "convert_x_time_unit on contingency table.importCsv",
            "table.importCsv",
            json!({ "sheet_id": "csv-inapp-cont", "archetype": "contingency", "csv": "A,B\n10,20\n30,40\n", "convert_x_time_unit": "hours" }),
        ),
        (
            "convert_x_time_unit on multiple_variables table.importCsv",
            "table.importCsv",
            json!({ "sheet_id": "csv-inapp-mv", "archetype": "multiple_variables", "csv": "A,B\n1,2\n3,4\n", "convert_x_time_unit": "seconds" }),
        ),
    ];

    for (label, cmd_id, params) in inapplicable_cases {
        if reg.get(cmd_id).is_none() {
            continue;
        }
        let before = s.clone();
        match s.execute(cmd_id, params.clone()) {
            Ok(outcome) => {
                silently_accepted.push(format!("`{cmd_id}` ({label}) silently ignored inapplicable option (payload: {})", outcome.payload));
                s = before;
            }
            Err(err) => {
                assert_eq!(s, before, "`{cmd_id}` ({label}) mutated session on error");
                assert_eq!(
                    err.code,
                    ErrorCode::BadInput,
                    "`{cmd_id}` ({label}) expected BadInput, got {:?}: {}",
                    err.code,
                    err.message()
                );
            }
        }
    }

    assert!(
        silently_accepted.is_empty(),
        "commands must refuse unknown and inapplicable options instead of silently ignoring them:\n  - {}",
        silently_accepted.join("\n  - ")
    );
}
