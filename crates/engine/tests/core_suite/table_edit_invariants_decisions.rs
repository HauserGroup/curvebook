//! Guard tests for the 2026-12-29 `table-edits` maintainer decisions:
//! F5, F6, Cochran–Armitage trend test blank columns vs explicit zeros, F13, F23, F24, and F25.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use crate::prelude::*;

fn assert_close(actual: f64, expected: f64, tol: f64, label: &str) {
    assert!((actual - expected).abs() <= tol, "{label}: expected {expected}, got {actual} (diff = {})", (actual - expected).abs());
}

fn scalar(s: &Session, sheet: &str, key: &str, ds_idx: Option<usize>) -> f64 {
    rs(s, sheet).lookup_scalar(key, ds_idx).unwrap_or_else(|| panic!("missing scalar `{key}` (ds={ds_idx:?}) on `{sheet}`"))
}

fn value(row: usize, col: usize, rep: usize) -> f64 {
    let wobble = ((row * 37 + col * 101 + rep * 59 + row * col * 13) % 97) as f64 / 97.0;
    12.0 + 1.9 * col as f64 + 0.6 * row as f64 + 2.3 * wobble
}

/// F5: Bland-Altman X vs Y survives inserting/deleting a column before that Y column by remapping
/// `xy_y_column` and keeping identical bias/LoA and methods labels; invalid combinations are refused.
#[test]
fn f5_bland_altman_xy_x_vs_y_remaps_y_column_and_keeps_bias_and_loa() {
    // 1. Single-Y XY table: default auto-locked X vs Y[0] survives inserting and filling col 0.
    let mut s = Session::new();
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "xy", "kind": "xy", "cols": 1, "rows": 9 }));
    ok_cmd(&mut s, "table.setTitles", json!({ "sheet_id": "xy", "x_title": "Reference", "titles": ["Alfa"] }));
    ok_cmd(&mut s, "table.setXCells", json!({ "sheet_id": "xy", "start_row": 0, "values": [10, 12, 14, 16, 18, 20, 22, 24, 26] }));
    let y0_edits: Vec<Value> = (0..9).map(|r| json!({ "row": r, "col": 0, "value": 10.5 + 2.0 * r as f64 + (r % 3) as f64 * 0.35 })).collect();
    ok_cmd(&mut s, "table.setCells", json!({ "sheet_id": "xy", "edits": y0_edits }));
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "ba", "source_sheet_id": "xy", "kind": "bland_altman" }));

    let bias_before = scalar(&s, "ba", "Bias", None);
    let sd_before = scalar(&s, "ba", "SDBias", None);
    let lo_before = scalar(&s, "ba", "LoALower", None);
    let hi_before = scalar(&s, "ba", "LoAUpper", None);

    // Insert a leading column at 0 and populate it with completely different values.
    ok_cmd(&mut s, "table.insertColumn", json!({ "sheet_id": "xy", "at_col": 0, "title": "Leading" }));
    let lead_edits: Vec<Value> = (0..9).map(|r| json!({ "row": r, "col": 0, "value": 900.0 + 7.0 * r as f64 })).collect();
    ok_cmd(&mut s, "table.setCells", json!({ "sheet_id": "xy", "edits": lead_edits }));

    let ba_after = rs(&s, "ba");
    assert_eq!(ba_after.status, ResultStatus::UpToDate, "F5: Bland-Altman X vs Y must stay UpToDate after column insert");
    match &ba_after.analysis.kind {
        AnalysisKind::BlandAltman(spec) => {
            assert_eq!(spec.xy_compare_x_vs_y, Some(true));
            assert_eq!(spec.xy_y_column, Some(1), "F5: xy_y_column must remap from 0 to 1");
        }
        other => panic!("expected BlandAltman, got {other:?}"),
    }
    assert_close(scalar(&s, "ba", "Bias", None), bias_before, 1e-12, "F5 Bias");
    assert_close(scalar(&s, "ba", "SDBias", None), sd_before, 1e-12, "F5 SDBias");
    assert_close(scalar(&s, "ba", "LoALower", None), lo_before, 1e-12, "F5 LoALower");
    assert_close(scalar(&s, "ba", "LoAUpper", None), hi_before, 1e-12, "F5 LoAUpper");
    assert_eq!(ba_after.tabs[0].column_headers, vec!["Reference vs. Alfa"]);
    let report = generate_methods_report(s.document(), &SheetId::new("ba"), ReportFormat::PlainText).unwrap();
    assert!(
        report.contains("Method agreement between Reference and Alfa") && !report.contains("Method agreement between Reference and Leading"),
        "F5: methods report must still name Reference and Alfa, not Leading:\n{report}"
    );

    // 2. Explicit non-first Y column (`xy_y_column: 2`) remaps across inserts/deletes and fails if deleted.
    let mut sm = Session::new();
    ok_cmd(&mut sm, "sheet.createData", json!({ "sheet_id": "xy3", "kind": "xy", "cols": 3, "rows": 8 }));
    ok_cmd(&mut sm, "table.setTitles", json!({ "sheet_id": "xy3", "x_title": "RefX", "titles": ["Alfa", "Bravo", "Carla"] }));
    ok_cmd(&mut sm, "table.setXCells", json!({ "sheet_id": "xy3", "start_row": 0, "values": [1, 2, 3, 4, 5, 6, 7, 8] }));
    let mut m_edits = Vec::new();
    for r in 0..8 {
        for c in 0..3 {
            m_edits.push(json!({ "row": r, "col": c, "value": (r + 1) as f64 + 2.5 * (c + 1) as f64 + (r % 2) as f64 * 0.2 }));
        }
    }
    ok_cmd(&mut sm, "table.setCells", json!({ "sheet_id": "xy3", "edits": m_edits }));
    ok_cmd(
        &mut sm,
        "stats.run",
        json!({ "sheet_id": "ba-c", "source_sheet_id": "xy3", "kind": "bland_altman", "xy_compare_x_vs_y": true, "xy_y_column": 2 }),
    );
    let c_bias = scalar(&sm, "ba-c", "Bias", None);
    let c_lo = scalar(&sm, "ba-c", "LoALower", None);
    let c_hi = scalar(&sm, "ba-c", "LoAUpper", None);

    ok_cmd(&mut sm, "table.insertColumn", json!({ "sheet_id": "xy3", "at_col": 1, "title": "Inserted" }));
    assert_eq!(rs(&sm, "ba-c").status, ResultStatus::UpToDate);
    match &rs(&sm, "ba-c").analysis.kind {
        AnalysisKind::BlandAltman(spec) => assert_eq!(spec.xy_y_column, Some(3)),
        other => panic!("expected BlandAltman, got {other:?}"),
    }
    assert_close(scalar(&sm, "ba-c", "Bias", None), c_bias, 1e-12, "F5 multi-Y insert Bias");
    assert_close(scalar(&sm, "ba-c", "LoALower", None), c_lo, 1e-12, "F5 multi-Y insert LoALower");
    assert_close(scalar(&sm, "ba-c", "LoAUpper", None), c_hi, 1e-12, "F5 multi-Y insert LoAUpper");

    ok_cmd(&mut sm, "table.deleteColumns", json!({ "sheet_id": "xy3", "cols": [0] }));
    assert_eq!(rs(&sm, "ba-c").status, ResultStatus::UpToDate);
    match &rs(&sm, "ba-c").analysis.kind {
        AnalysisKind::BlandAltman(spec) => assert_eq!(spec.xy_y_column, Some(2)),
        other => panic!("expected BlandAltman, got {other:?}"),
    }
    assert_close(scalar(&sm, "ba-c", "Bias", None), c_bias, 1e-12, "F5 multi-Y delete earlier col Bias");

    // Populate surviving col 0 (`Inserted`) with valid data BEFORE deleting Carla so a clamped
    // `xy_y_column: Some(0)` cannot hide behind a blank column (Blocking #1).
    let fill_col0: Vec<Value> = (0..8).map(|r| json!({ "row": r, "col": 0, "value": 50.0 + 1.5 * r as f64 })).collect();
    ok_cmd(&mut sm, "table.setCells", json!({ "sheet_id": "xy3", "edits": fill_col0 }));
    assert_close(scalar(&sm, "ba-c", "Bias", None), c_bias, 1e-12, "F5 populating col 0 keeps Carla Bias");

    // Deleting Carla itself must fail cleanly and STAY Failed even after a later cell edit.
    ok_cmd(&mut sm, "table.deleteColumns", json!({ "sheet_id": "xy3", "cols": [2] }));
    assert!(
        matches!(rs(&sm, "ba-c").status, ResultStatus::Failed { .. }),
        "F5: deleting the target xy_y_column must mark Bland-Altman Failed even when col 0 is populated, got {:?}",
        rs(&sm, "ba-c").status
    );
    match &rs(&sm, "ba-c").analysis.kind {
        AnalysisKind::BlandAltman(spec) => {
            assert!(
                spec.xy_y_column.is_some_and(|idx| idx >= 2),
                "F5: deleting targeted xy_y_column must poison it OOB instead of clamping to 0, got {:?}",
                spec.xy_y_column
            );
        }
        other => panic!("expected BlandAltman, got {other:?}"),
    }
    ok_cmd(&mut sm, "table.setCell", json!({ "sheet_id": "xy3", "row": 0, "col": 0, "value": 55.0 }));
    assert!(
        matches!(rs(&sm, "ba-c").status, ResultStatus::Failed { .. }),
        "F5: deleted xy_y_column Bland-Altman must stay Failed after subsequent cell edit, got {:?}",
        rs(&sm, "ba-c").status
    );

    // 3. Invalid `xy_y_column` usage is rejected with BadInput.
    let err_yy = sm
        .execute("stats.run", json!({ "source_sheet_id": "xy3", "kind": "bland_altman", "xy_compare_x_vs_y": false, "xy_y_column": 1 }))
        .expect_err("xy_y_column must be refused when xy_compare_x_vs_y is false");
    assert_eq!(err_yy.code, ErrorCode::BadInput);
    ok_cmd(&mut sm, "sheet.createData", json!({ "sheet_id": "col", "kind": "column", "cols": 2, "rows": 4 }));
    let err_col = sm
        .execute("stats.run", json!({ "source_sheet_id": "col", "kind": "bland_altman", "xy_y_column": 0 }))
        .expect_err("xy_y_column must be refused on non-XY table");
    assert_eq!(err_col.code, ErrorCode::BadInput);
}

/// F5 (Blocking #1 + M2): Legacy 2-col XY `xy_compare_x_vs_y: None` locks `Some(false)` on column
/// deletion instead of flipping to X-vs-Y mode, and `analysis.updateParams` toggling
/// `xy_compare_x_vs_y` to `true` normalizes `(column_a, column_b)` to `(0, 1)`.
#[test]
fn f5_bland_altman_legacy_delete_and_update_params_toggle() {
    // 1. Legacy 2-col XY spec with `xy_compare_x_vs_y: None`: deleting col 1 locks `Some(false)`
    // instead of flipping to X-vs-Y mode on the surviving Y column.
    let mut s_leg = Session::new();
    ok_cmd(&mut s_leg, "sheet.createData", json!({ "sheet_id": "xy2", "kind": "xy", "cols": 2, "rows": 6 }));
    ok_cmd(&mut s_leg, "table.setTitles", json!({ "sheet_id": "xy2", "x_title": "RefX", "titles": ["Alfa", "Bravo"] }));
    ok_cmd(&mut s_leg, "table.setXCells", json!({ "sheet_id": "xy2", "start_row": 0, "values": [1, 2, 3, 4, 5, 6] }));
    let leg_edits: Vec<Value> = (0..6)
        .flat_map(|r| [json!({ "row": r, "col": 0, "value": 10.0 + r as f64 }), json!({ "row": r, "col": 1, "value": 20.0 + 1.5 * r as f64 })])
        .collect();
    ok_cmd(&mut s_leg, "table.setCells", json!({ "sheet_id": "xy2", "edits": leg_edits }));
    let leg_spec = AnalysisSpec::new("ba-leg", "xy2", AnalysisKind::BlandAltman(BlandAltmanSpec::default())).unwrap();
    ok_cmd(&mut s_leg, "analysis.run", json!({ "spec": leg_spec }));
    assert_eq!(rs(&s_leg, "ba-leg").status, ResultStatus::UpToDate);
    ok_cmd(&mut s_leg, "table.deleteColumns", json!({ "sheet_id": "xy2", "cols": [1] }));
    match &rs(&s_leg, "ba-leg").analysis.kind {
        AnalysisKind::BlandAltman(spec) => {
            assert_eq!(spec.xy_compare_x_vs_y, Some(false), "legacy 2-col XY delete must lock Some(false) rather than flipping to X-vs-Y");
        }
        other => panic!("expected BlandAltman, got {other:?}"),
    }
    assert!(matches!(rs(&s_leg, "ba-leg").status, ResultStatus::Failed { .. }));

    // 2. `analysis.updateParams` toggling `xy_compare_x_vs_y` from `false` (with non-default column_a/column_b)
    // to `true` normalizes `(column_a, column_b)` to `(0, 1)`, and toggling back to `false` clears `xy_y_column` (M2).
    let mut s_up = Session::new();
    ok_cmd(&mut s_up, "sheet.createData", json!({ "sheet_id": "xy3", "kind": "xy", "cols": 3, "rows": 6 }));
    ok_cmd(&mut s_up, "table.setTitles", json!({ "sheet_id": "xy3", "x_title": "RefX", "titles": ["Alfa", "Bravo", "Carla"] }));
    ok_cmd(&mut s_up, "table.setXCells", json!({ "sheet_id": "xy3", "start_row": 0, "values": [10, 20, 30, 40, 50, 60] }));
    let up_edits: Vec<Value> = (0..6)
        .flat_map(|r| {
            let x = (r + 1) as f64 * 10.0;
            [
                json!({ "row": r, "col": 0, "value": x + 1.0 }),
                json!({ "row": r, "col": 1, "value": x + 3.0 }),
                json!({ "row": r, "col": 2, "value": x + 7.0 + (r % 2) as f64 * 0.4 }),
            ]
        })
        .collect();
    ok_cmd(&mut s_up, "table.setCells", json!({ "sheet_id": "xy3", "edits": up_edits }));
    ok_cmd(
        &mut s_up,
        "stats.run",
        json!({ "sheet_id": "ba-toggle", "source_sheet_id": "xy3", "kind": "bland_altman", "xy_compare_x_vs_y": false, "column_a": 1, "column_b": 2 }),
    );
    ok_cmd(&mut s_up, "analysis.updateParams", json!({ "sheet_id": "ba-toggle", "xy_compare_x_vs_y": true, "xy_y_column": 2 }));
    assert_eq!(rs(&s_up, "ba-toggle").status, ResultStatus::UpToDate);
    match &rs(&s_up, "ba-toggle").analysis.kind {
        AnalysisKind::BlandAltman(spec) => {
            assert_eq!((spec.column_a, spec.column_b, spec.xy_compare_x_vs_y, spec.xy_y_column), (0, 1, Some(true), Some(2)));
        }
        other => panic!("expected BlandAltman, got {other:?}"),
    }
    assert_close(scalar(&s_up, "ba-toggle", "Bias", None), -7.2, 1e-9, "M2 updateParams X - Carla bias");
    ok_cmd(&mut s_up, "analysis.updateParams", json!({ "sheet_id": "ba-toggle", "xy_compare_x_vs_y": false }));
    match &rs(&s_up, "ba-toggle").analysis.kind {
        AnalysisKind::BlandAltman(spec) => {
            assert_eq!((spec.xy_compare_x_vs_y, spec.xy_y_column), (Some(false), None));
        }
        other => panic!("expected BlandAltman, got {other:?}"),
    }
}

/// F6: Grouped three-way ANOVA fails with a clear plain-English message naming the 4-column
/// requirement when a 5th blank column is inserted, and keeps working identically when 4 columns
/// are explicitly selected.
#[test]
fn f6_grouped_three_way_anova_explains_four_column_requirement_and_keeps_explicit_selection() {
    let mut s = Session::new();
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "g", "kind": "grouped", "cols": 4, "rows": 4, "replicates": 3 }));
    ok_cmd(&mut s, "table.setGroupTitles", json!({ "sheet_id": "g", "titles": ["Alfa", "Bravo", "Carla", "Delta"] }));
    ok_cmd(&mut s, "table.setRowTitles", json!({ "sheet_id": "g", "titles": ["Quartz", "Topaz", "Beryl", "Mica"] }));
    let mut edits = Vec::new();
    for r in 0..4 {
        for c in 0..4 {
            for k in 0..3 {
                edits.push(json!({ "row": r, "col": c, "subcol": k, "value": value(r, c, k) }));
            }
        }
    }
    ok_cmd(&mut s, "table.setCells", json!({ "sheet_id": "g", "edits": edits }));

    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "tw-all", "source_sheet_id": "g", "kind": "three_way_anova", "multiplicity": "bonferroni" }));
    ok_cmd(
        &mut s,
        "stats.run",
        json!({
            "sheet_id": "tw-sel",
            "source_sheet_id": "g",
            "kind": "three_way_anova",
            "selected_data_sets": [0, 1, 2, 3],
            "multiplicity": "bonferroni",
            "comparison_family_mode": "preselected_pairs",
            "preselected_pairs": [[1, 11]]
        }),
    );

    assert_eq!(rs(&s, "tw-all").status, ResultStatus::UpToDate);
    assert_eq!(rs(&s, "tw-sel").status, ResultStatus::UpToDate);
    let sel_scalars_before: Vec<(String, Option<usize>, f64)> =
        rs(&s, "tw-sel").scalars.iter().map(|e| (e.key.clone(), e.data_set_index, e.value)).collect();
    let sel_pairs_before: Vec<(String, String, f64)> =
        rs(&s, "tw-sel").pairwise_comparisons.iter().map(|c| (c.label_a.clone(), c.label_b.clone(), c.raw_p_or_q)).collect();

    // Insert a 5th blank column at col 0.
    ok_cmd(&mut s, "table.insertColumn", json!({ "sheet_id": "g", "at_col": 0, "title": "BlankFifth" }));

    match &rs(&s, "tw-all").status {
        ResultStatus::Failed { message, .. } => {
            assert!(
                message.contains("grouped three-way ANOVA requires exactly 4 columns")
                    && message.contains("got 5")
                    && message.contains("explicitly select 4 columns"),
                "F6: expected plain-English 4-column explanation with count 5 and remediation, got: {message}"
            );
            assert!(!message.contains("three_way_column_count"), "F6: must not leak raw parameter name: {message}");
        }
        other => panic!("F6: unselected three-way ANOVA on 5 columns must fail clearly, got {other:?}"),
    }

    let sel_after = rs(&s, "tw-sel");
    assert_eq!(sel_after.status, ResultStatus::UpToDate, "F6: explicitly selected 4-column three-way ANOVA must stay UpToDate");
    assert_eq!(sel_after.analysis.selected_data_sets, vec![1, 2, 3, 4]);
    let sel_scalars_after: Vec<(String, Option<usize>, f64)> = sel_after.scalars.iter().map(|e| (e.key.clone(), e.data_set_index, e.value)).collect();
    assert_eq!(sel_scalars_after.len(), sel_scalars_before.len());
    for (b, a) in sel_scalars_before.iter().zip(sel_scalars_after.iter()) {
        assert_eq!(b.0, a.0, "scalar key mismatch");
        assert_close(a.2, b.2, 1e-12, &format!("F6 selected three-way scalar {}", b.0));
    }
    let sel_pairs_after: Vec<(String, String, f64)> =
        sel_after.pairwise_comparisons.iter().map(|c| (c.label_a.clone(), c.label_b.clone(), c.raw_p_or_q)).collect();
    assert_eq!(sel_pairs_after.len(), sel_pairs_before.len());
    for (b, a) in sel_pairs_before.iter().zip(sel_pairs_after.iter()) {
        assert_eq!((&a.0, &a.1), (&b.0, &b.1), "F6 selected three-way pair labels must stay identical");
        assert_close(a.2, b.2, 1e-12, "F6 selected three-way pair P");
    }

    // Appending and filling a 6th column still fails unselected clearly ("got 6") while keeping selected identical.
    ok_cmd(&mut s, "table.insertColumn", json!({ "sheet_id": "g", "at_col": 5, "title": "Sixth" }));
    let fill_sixth: Vec<Value> =
        (0..4).flat_map(|r| (0..3).map(move |k| json!({ "row": r, "col": 5, "subcol": k, "value": 500.0 + (r * 3 + k) as f64 }))).collect();
    ok_cmd(&mut s, "table.setCells", json!({ "sheet_id": "g", "edits": fill_sixth }));
    assert!(
        matches!(&rs(&s, "tw-all").status, ResultStatus::Failed { message, .. } if message.contains("got 6") && message.contains("requires exactly 4 columns"))
    );
    assert_eq!(rs(&s, "tw-sel").status, ResultStatus::UpToDate);
}

/// Trend test (Cochran–Armitage): inserting an all-blank (or all-excluded) column in a Contingency
/// table keeps the Cochran–Armitage trend P and Z identical and emits a named note across checklist,
/// primary footnote, and methods report; explicit `0` counts keep their ordinal slot.
#[test]
fn trend_test_skips_all_blank_columns_with_note_and_preserves_explicit_zero_slots() {
    let mut s = Session::new();
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "ct", "kind": "contingency", "cols": 3, "rows": 2 }));
    ok_cmd(&mut s, "table.setGroupTitles", json!({ "sheet_id": "ct", "titles": ["Low", "Mid", "High"] }));
    ok_cmd(&mut s, "table.setRowTitles", json!({ "sheet_id": "ct", "titles": ["Event", "NoEvent"] }));
    ok_cmd(
        &mut s,
        "table.setCells",
        json!({
            "sheet_id": "ct",
            "edits": [
                { "row": 0, "col": 0, "value": 20 }, { "row": 0, "col": 1, "value": 5 },  { "row": 0, "col": 2, "value": 5 },
                { "row": 1, "col": 0, "value": 0 },  { "row": 1, "col": 1, "value": 15 }, { "row": 1, "col": 2, "value": 15 }
            ]
        }),
    );
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "trend", "source_sheet_id": "ct", "kind": "contingency", "method": "CochranArmitageTrend" }));
    let base_z = scalar(&s, "trend", "Cochran-Armitage Z", None);
    let base_p = scalar(&s, "trend", "Cochran-Armitage P", None);
    assert!(rs(&s, "trend").checklist.iter().all(|c| c.assumption != "Blank columns skipped"));

    // 1. Insert a completely blank column in the middle -> identical Z and P + named note everywhere.
    ok_cmd(&mut s, "table.insertColumn", json!({ "sheet_id": "ct", "at_col": 1, "title": "BlankGap" }));
    let res_blank = rs(&s, "trend");
    assert_eq!(res_blank.status, ResultStatus::UpToDate);
    assert_close(scalar(&s, "trend", "Cochran-Armitage Z", None), base_z, 1e-12, "blank column keeps Z");
    assert_close(scalar(&s, "trend", "Cochran-Armitage P", None), base_p, 1e-12, "blank column keeps P");
    let check_item = res_blank
        .checklist
        .iter()
        .find(|c| c.assumption == "Blank columns skipped")
        .expect("trend test must emit `Blank columns skipped` checklist warning");
    assert_eq!(check_item.status, ChecklistStatus::Warn);
    assert!(check_item.explanation.contains("BlankGap"), "checklist must name BlankGap: {}", check_item.explanation);
    assert!(
        res_blank.tabs.iter().find(|t| t.id == "contingency-main").is_some_and(|t| t.footnotes.iter().any(|f| f.contains("BlankGap"))),
        "contingency-main footnote must name BlankGap"
    );
    let methods = generate_methods_report(s.document(), &SheetId::new("trend"), ReportFormat::PlainText).unwrap();
    assert!(methods.contains("BlankGap"), "methods report must mention skipped BlankGap column:\n{methods}");

    // 2. Populating `BlankGap` with values and excluding all of its cells still skips it cleanly.
    ok_cmd(&mut s, "table.setCells", json!({ "sheet_id": "ct", "edits": [{ "row": 0, "col": 1, "value": 9 }, { "row": 1, "col": 1, "value": 4 }] }));
    ok_cmd(&mut s, "table.excludeCells", json!({ "sheet_id": "ct", "cells": [{ "row": 0, "col": 1 }, { "row": 1, "col": 1 }], "excluded": true }));
    assert_close(scalar(&s, "trend", "Cochran-Armitage P", None), base_p, 1e-12, "all-excluded column keeps P");
    assert!(rs(&s, "trend").checklist.iter().any(|c| c.assumption == "Blank columns skipped" && c.explanation.contains("BlankGap")));

    // 3. Explicit `0` counts in that middle column keep their ordinal slot (shifting Z and P, with no blank-column warning).
    ok_cmd(&mut s, "table.excludeCells", json!({ "sheet_id": "ct", "cells": [{ "row": 0, "col": 1 }, { "row": 1, "col": 1 }], "excluded": false }));
    ok_cmd(&mut s, "table.setCells", json!({ "sheet_id": "ct", "edits": [{ "row": 0, "col": 1, "value": 0 }, { "row": 1, "col": 1, "value": 0 }] }));
    let res_zero = rs(&s, "trend");
    assert_eq!(res_zero.status, ResultStatus::UpToDate);
    let zero_z = scalar(&s, "trend", "Cochran-Armitage Z", None);
    let zero_p = scalar(&s, "trend", "Cochran-Armitage P", None);
    assert!((zero_z - base_z).abs() > 1e-3, "explicit 0 column must shift Cochran-Armitage Z ({zero_z} vs {base_z})");
    assert!((zero_p - base_p).abs() > 1e-7 && zero_p < base_p * 0.5, "explicit 0 column must shift Cochran-Armitage P ({zero_p} vs {base_p})");
    assert!(
        res_zero.checklist.iter().all(|c| c.assumption != "Blank columns skipped"),
        "explicit 0 column must NOT be reported as a skipped blank column"
    );
}

/// F13: Excluding the comparison control curve in a nonlinear fit keeps the fit valid (`UpToDate`)
/// and surfaces a prominent warning naming the excluded control group across checklist, primary
/// tab footnotes, and methods report (both MV grouped fits and XY multi-Y fits).
#[test]
fn f13_excluded_control_curve_keeps_fit_valid_with_prominent_warning() {
    // 1. MultipleVariables grouped nonlinear fit with control = Vehicle.
    let mut s = Session::new();
    let rows = 24;
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "mv", "kind": "multiple_variables", "cols": 3, "rows": rows }));
    ok_cmd(&mut s, "table.setTitles", json!({ "sheet_id": "mv", "titles": ["Response", "Dose", "X"] }));
    let doses = ["Vehicle", "Lower", "Middle", "Upper"];
    let mut edits = Vec::new();
    for r in 0..rows {
        let d = r % 4;
        let x = 1.0 + (r / 4) as f64;
        let slope = [0.5, 1.4, 2.2, 3.1][d];
        let y = 5.0 + slope * x + ((r * 17) % 5) as f64 * 0.05;
        edits.push(json!({ "row": r, "col": 0, "value": y }));
        edits.push(json!({ "row": r, "col": 1, "value": doses[d] }));
        edits.push(json!({ "row": r, "col": 2, "value": x }));
    }
    ok_cmd(&mut s, "table.setCells", json!({ "sheet_id": "mv", "edits": edits }));
    ok_cmd(
        &mut s,
        "fit.run",
        json!({
            "sheet_id": "fit-mv",
            "source_sheet_id": "mv",
            "kind": "straight_line",
            "mv_group_columns": [1],
            "mv_x_columns": [2],
            "mv_y_column": 0,
            "parameter_contrasts": {
                "family": { "VsControl": { "control_dataset_index": 0 } },
                "adjustment": "Holm",
                "prefer_profile_ci": false
            }
        }),
    );
    assert!(rs(&s, "fit-mv").tabs.iter().any(|t| t.id == "curve_parameter_contrasts"));
    let lower_slope_before = scalar(&s, "fit-mv", "Slope", Some(1));
    let middle_slope_before = scalar(&s, "fit-mv", "Slope", Some(2));
    let upper_slope_before = scalar(&s, "fit-mv", "Slope", Some(3));

    // Exclude every Response cell belonging to Vehicle.
    let veh_cells: Vec<Value> = (0..rows).filter(|r| r % 4 == 0).map(|r| json!({ "row": r, "col": 0 })).collect();
    ok_cmd(&mut s, "table.excludeCells", json!({ "sheet_id": "mv", "cells": veh_cells, "excluded": true }));

    let res_mv = rs(&s, "fit-mv");
    assert_eq!(res_mv.status, ResultStatus::UpToDate, "F13: fit must stay UpToDate when control curve is excluded");
    assert!(
        res_mv.tabs.iter().all(|t| t.id != "curve_parameter_contrasts"),
        "F13: contrasts must be omitted rather than silently switching to another control"
    );
    // Remaining 3 active groups (Lower, Middle, Upper) keep their exact fitted slopes.
    assert_close(scalar(&s, "fit-mv", "Slope", Some(0)), lower_slope_before, 1e-9, "F13 MV Lower slope");
    assert_close(scalar(&s, "fit-mv", "Slope", Some(1)), middle_slope_before, 1e-9, "F13 MV Middle slope");
    assert_close(scalar(&s, "fit-mv", "Slope", Some(2)), upper_slope_before, 1e-9, "F13 MV Upper slope");
    assert!(res_mv.lookup_scalar("Slope", Some(3)).is_none(), "F13 MV excluded Vehicle curve must not be fitted");

    let warn_item = res_mv
        .checklist
        .iter()
        .find(|c| c.assumption == "Parameter contrasts (excluded control)")
        .expect("F13: missing excluded-control checklist warning");
    assert_eq!(warn_item.status, ChecklistStatus::Warn);
    assert!(warn_item.diagnostic_metric.as_deref().is_some_and(|m| m.contains("Vehicle")));
    assert!(warn_item.explanation.contains("Vehicle") && warn_item.explanation.contains("omitted"));
    for tab_id in ["nonlinear_parameters", "nonlinear_gof"] {
        let tab = res_mv.tabs.iter().find(|t| t.id == tab_id).unwrap_or_else(|| panic!("missing tab {tab_id}"));
        assert!(
            tab.footnotes.iter().any(|f| f.contains("Warning:") && f.contains("Vehicle")),
            "F13: tab `{tab_id}` must carry Warning footnote naming Vehicle, got {:?}",
            tab.footnotes
        );
    }
    let methods_mv = generate_methods_report(s.document(), &SheetId::new("fit-mv"), ReportFormat::PlainText).unwrap();
    assert!(methods_mv.contains("Vehicle") && methods_mv.contains("omitted"), "F13: methods report must note omitted contrasts:\n{methods_mv}");

    // Restoring Vehicle restores contrasts and clears the excluded-control warning.
    ok_cmd(&mut s, "table.excludeCells", json!({ "sheet_id": "mv", "cells": veh_cells, "excluded": false }));
    assert!(rs(&s, "fit-mv").tabs.iter().any(|t| t.id == "curve_parameter_contrasts"));
    assert!(rs(&s, "fit-mv").checklist.iter().all(|c| c.assumption != "Parameter contrasts (excluded control)"));

    // 2. XY multi-Y fit with control = Alfa excluded.
    let mut sxy = Session::new();
    ok_cmd(&mut sxy, "sheet.createData", json!({ "sheet_id": "xy", "kind": "xy", "cols": 3, "rows": 6 }));
    ok_cmd(&mut sxy, "table.setGroupTitles", json!({ "sheet_id": "xy", "titles": ["Alfa", "Bravo", "Carla"] }));
    ok_cmd(&mut sxy, "table.setXCells", json!({ "sheet_id": "xy", "start_row": 0, "values": [1, 2, 3, 4, 5, 6] }));
    let mut xy_edits = Vec::new();
    for r in 0..6 {
        let x = (r + 1) as f64;
        xy_edits.push(json!({ "row": r, "col": 0, "value": 2.0 + 0.8 * x }));
        xy_edits.push(json!({ "row": r, "col": 1, "value": 3.0 + 1.9 * x }));
        xy_edits.push(json!({ "row": r, "col": 2, "value": 1.0 + 2.7 * x }));
    }
    ok_cmd(&mut sxy, "table.setCells", json!({ "sheet_id": "xy", "edits": xy_edits }));
    ok_cmd(
        &mut sxy,
        "fit.run",
        json!({
            "sheet_id": "fit-xy",
            "source_sheet_id": "xy",
            "kind": "straight_line",
            "parameter_contrasts": {
                "family": { "VsControl": { "control_dataset_index": 0 } },
                "adjustment": "Holm",
                "prefer_profile_ci": false
            }
        }),
    );
    let bravo_slope_before = scalar(&sxy, "fit-xy", "Slope", Some(1));
    let alfa_cells: Vec<Value> = (0..6).map(|r| json!({ "row": r, "col": 0 })).collect();
    ok_cmd(&mut sxy, "table.excludeCells", json!({ "sheet_id": "xy", "cells": alfa_cells, "excluded": true }));

    let res_xy = rs(&sxy, "fit-xy");
    assert_eq!(res_xy.status, ResultStatus::UpToDate, "F13 XY fit must remain UpToDate");
    assert_close(scalar(&sxy, "fit-xy", "Slope", Some(1)), bravo_slope_before, 1e-9, "F13 XY Bravo slope");
    assert!(
        res_xy
            .checklist
            .iter()
            .any(|c| c.assumption == "Parameter contrasts (excluded control)" && c.status == ChecklistStatus::Warn && c.explanation.contains("Alfa")),
        "F13 XY checklist must warn naming excluded control Alfa"
    );
}

/// F23: MANOVA, Cochran–Mantel–Haenszel (CMH), and Competing Risks persist inferred default MV
/// columns at creation so inserting or filling new columns never alters Pillai's trace, CMH P, or CIF.
#[test]
fn f23_manova_cmh_and_competing_risks_persist_default_mv_columns() {
    // 1. MANOVA: persists group_column & response_columns; neither leading blank/filled nor appended column alters Pillai's trace.
    let mut sm = Session::new();
    ok_cmd(&mut sm, "sheet.createData", json!({ "sheet_id": "mv", "kind": "multiple_variables", "cols": 4, "rows": 12 }));
    ok_cmd(&mut sm, "table.setTitles", json!({ "sheet_id": "mv", "titles": ["Group", "Y1", "Y2", "Y3"] }));
    let mut m_edits = Vec::new();
    for r in 0..12 {
        let g = ["A", "B", "C"][r % 3];
        m_edits.push(json!({ "row": r, "col": 0, "value": g }));
        m_edits.push(json!({ "row": r, "col": 1, "value": 10.0 + (r % 3) as f64 * 4.5 + value(r, 1, 0) * 0.2 }));
        m_edits.push(json!({ "row": r, "col": 2, "value": 20.0 + (r % 3) as f64 * 2.5 + value(r, 2, 0) * 0.3 }));
        m_edits.push(json!({ "row": r, "col": 3, "value": 5.0 + (r % 3) as f64 * 3.0 + value(r, 3, 0) * 0.15 }));
    }
    ok_cmd(&mut sm, "table.setCells", json!({ "sheet_id": "mv", "edits": m_edits }));
    ok_cmd(&mut sm, "stats.run", json!({ "sheet_id": "man", "source_sheet_id": "mv", "kind": "manova" }));
    let pillai_before = scalar(&sm, "man", "Pillai's trace", None);
    match &rs(&sm, "man").analysis.kind {
        AnalysisKind::Manova(spec) => {
            assert_eq!(spec.group_column, Some(0));
            assert_eq!(spec.response_columns, vec![1, 2, 3]);
        }
        other => panic!("expected Manova, got {other:?}"),
    }
    // Insert blank column at 0 -> stays UpToDate with same Pillai's trace.
    ok_cmd(&mut sm, "table.insertColumn", json!({ "sheet_id": "mv", "at_col": 0, "title": "LeadBlank" }));
    assert_eq!(rs(&sm, "man").status, ResultStatus::UpToDate);
    assert_close(scalar(&sm, "man", "Pillai's trace", None), pillai_before, 1e-12, "F23 MANOVA blank col 0");
    // Fill col 0 and append/fill a trailing numeric column -> Pillai's trace still unchanged.
    let fill_lead: Vec<Value> = (0..12).map(|r| json!({ "row": r, "col": 0, "value": 100.0 + (r * r) as f64 })).collect();
    ok_cmd(&mut sm, "table.setCells", json!({ "sheet_id": "mv", "edits": fill_lead }));
    ok_cmd(&mut sm, "table.insertColumn", json!({ "sheet_id": "mv", "at_col": 5, "title": "TrailNum" }));
    let fill_trail: Vec<Value> = (0..12).map(|r| json!({ "row": r, "col": 5, "value": 50.0 + 9.0 * (r % 3) as f64 })).collect();
    ok_cmd(&mut sm, "table.setCells", json!({ "sheet_id": "mv", "edits": fill_trail }));
    assert_close(scalar(&sm, "man", "Pillai's trace", None), pillai_before, 1e-12, "F23 MANOVA filled extra cols");
    match &rs(&sm, "man").analysis.kind {
        AnalysisKind::Manova(spec) => {
            assert_eq!(spec.group_column, Some(1));
            assert_eq!(spec.response_columns, vec![2, 3, 4]);
        }
        other => panic!("expected Manova, got {other:?}"),
    }

    // 2. CMH (Mantel-Haenszel): persists exposure/outcome/stratum/count columns.
    let mut sc = Session::new();
    ok_cmd(&mut sc, "sheet.createData", json!({ "sheet_id": "mv", "kind": "multiple_variables", "cols": 4, "rows": 8 }));
    ok_cmd(&mut sc, "table.setTitles", json!({ "sheet_id": "mv", "titles": ["Exposure", "Outcome", "Stratum", "Count"] }));
    let cmh_rows = [
        ("E1", "O1", "S1", 10.0),
        ("E1", "O2", "S1", 5.0),
        ("E2", "O1", "S1", 4.0),
        ("E2", "O2", "S1", 12.0),
        ("E1", "O1", "S2", 8.0),
        ("E1", "O2", "S2", 6.0),
        ("E2", "O1", "S2", 3.0),
        ("E2", "O2", "S2", 11.0),
    ];
    let cmh_edits: Vec<Value> = cmh_rows
        .iter()
        .enumerate()
        .flat_map(|(r, &(e, o, st, cnt))| {
            [
                json!({ "row": r, "col": 0, "value": e }),
                json!({ "row": r, "col": 1, "value": o }),
                json!({ "row": r, "col": 2, "value": st }),
                json!({ "row": r, "col": 3, "value": cnt }),
            ]
        })
        .collect();
    ok_cmd(&mut sc, "table.setCells", json!({ "sheet_id": "mv", "edits": cmh_edits }));
    ok_cmd(&mut sc, "stats.run", json!({ "sheet_id": "cmh", "source_sheet_id": "mv", "kind": "cmh" }));
    let cmh_p_before = scalar(&sc, "cmh", "CMH P", None);
    match &rs(&sc, "cmh").analysis.kind {
        AnalysisKind::CochranMantelHaenszel(spec) => {
            assert_eq!((spec.exposure_column, spec.outcome_column, spec.stratum_column, spec.count_column), (Some(0), Some(1), Some(2), Some(3)));
        }
        other => panic!("expected CMH, got {other:?}"),
    }
    ok_cmd(&mut sc, "table.insertColumn", json!({ "sheet_id": "mv", "at_col": 0, "title": "NewText" }));
    let text_edits: Vec<Value> = (0..8).map(|r| json!({ "row": r, "col": 0, "value": if r < 4 { "X1" } else { "X2" } })).collect();
    ok_cmd(&mut sc, "table.setCells", json!({ "sheet_id": "mv", "edits": text_edits }));
    assert_eq!(rs(&sc, "cmh").status, ResultStatus::UpToDate);
    assert_close(scalar(&sc, "cmh", "CMH P", None), cmh_p_before, 1e-12, "F23 CMH P after leading text col");
    match &rs(&sc, "cmh").analysis.kind {
        AnalysisKind::CochranMantelHaenszel(spec) => {
            assert_eq!((spec.exposure_column, spec.outcome_column, spec.stratum_column, spec.count_column), (Some(1), Some(2), Some(3), Some(4)));
        }
        other => panic!("expected CMH, got {other:?}"),
    }

    // 3. Competing Risks: persists time/status/group columns; stays valid while col 0 is blank AND after filling.
    let mut sr = Session::new();
    ok_cmd(&mut sr, "sheet.createData", json!({ "sheet_id": "mv", "kind": "multiple_variables", "cols": 3, "rows": 8 }));
    ok_cmd(&mut sr, "table.setTitles", json!({ "sheet_id": "mv", "titles": ["Time", "Status", "Arm"] }));
    let cr_rows =
        [(2.0, 1.0, "A"), (4.0, 2.0, "A"), (6.0, 0.0, "A"), (8.0, 1.0, "A"), (1.0, 2.0, "B"), (3.0, 1.0, "B"), (5.0, 1.0, "B"), (7.0, 0.0, "B")];
    let cr_edits: Vec<Value> = cr_rows
        .iter()
        .enumerate()
        .flat_map(|(r, &(t, st, arm))| {
            [json!({ "row": r, "col": 0, "value": t }), json!({ "row": r, "col": 1, "value": st }), json!({ "row": r, "col": 2, "value": arm })]
        })
        .collect();
    ok_cmd(&mut sr, "table.setCells", json!({ "sheet_id": "mv", "edits": cr_edits }));
    ok_cmd(&mut sr, "stats.run", json!({ "sheet_id": "cr", "source_sheet_id": "mv", "kind": "competing_risks" }));
    let cif0_before = scalar(&sr, "cr", "Final CIF (primary)", Some(0));
    let cif1_before = scalar(&sr, "cr", "Final CIF (primary)", Some(1));
    match &rs(&sr, "cr").analysis.kind {
        AnalysisKind::CompetingRisks(spec) => assert_eq!((spec.time_column, spec.status_column, spec.group_column), (Some(0), Some(1), Some(2))),
        other => panic!("expected CompetingRisks, got {other:?}"),
    }
    ok_cmd(&mut sr, "table.insertColumn", json!({ "sheet_id": "mv", "at_col": 0, "title": "BlankLead" }));
    assert_eq!(rs(&sr, "cr").status, ResultStatus::UpToDate, "F23: Competing Risks must not fail when leading blank col is inserted");
    assert_close(scalar(&sr, "cr", "Final CIF (primary)", Some(0)), cif0_before, 1e-12, "F23 CR CIF0 blank");
    let cr_lead: Vec<Value> = (0..8).map(|r| json!({ "row": r, "col": 0, "value": 99.0 - r as f64 })).collect();
    ok_cmd(&mut sr, "table.setCells", json!({ "sheet_id": "mv", "edits": cr_lead }));
    assert_close(scalar(&sr, "cr", "Final CIF (primary)", Some(0)), cif0_before, 1e-12, "F23 CR CIF0 filled");
    assert_close(scalar(&sr, "cr", "Final CIF (primary)", Some(1)), cif1_before, 1e-12, "F23 CR CIF1 filled");
    match &rs(&sr, "cr").analysis.kind {
        AnalysisKind::CompetingRisks(spec) => assert_eq!((spec.time_column, spec.status_column, spec.group_column), (Some(1), Some(2), Some(3))),
        other => panic!("expected CompetingRisks, got {other:?}"),
    }
}

/// F24: Table archetype conversions (XY -> MV, Column -> XY, XY -> Column, MV -> XY) either
/// preserve the exact compared groups/columns or fail clearly — never silently switching
/// regression variables or ANOVA control groups.
#[test]
fn f24_table_archetype_conversions_preserve_groups_or_fail_clearly() {
    // 1. XY -> MultipleVariables: multi-Y linear regression fails clearly (never regresses Delta on Bravo);
    // single-Y linear and multi-Y nonlinear fits keep exact slopes and control contrasts.
    let mut s_xy = Session::new();
    ok_cmd(&mut s_xy, "sheet.createData", json!({ "sheet_id": "xy", "kind": "xy", "cols": 4, "rows": 7 }));
    ok_cmd(&mut s_xy, "table.setTitles", json!({ "sheet_id": "xy", "x_title": "Dose", "titles": ["Alfa", "Bravo", "Carla", "Delta"] }));
    ok_cmd(&mut s_xy, "table.setXCells", json!({ "sheet_id": "xy", "start_row": 0, "values": [1, 2, 3, 4, 5, 6, 7] }));
    let mut xy_edits = Vec::new();
    for r in 0..7 {
        let x = (r + 1) as f64;
        xy_edits.push(json!({ "row": r, "col": 0, "value": 10.0 + 0.50 * x }));
        xy_edits.push(json!({ "row": r, "col": 1, "value": 3.0 + 1.66 * x + (r % 2) as f64 * 0.04 }));
        xy_edits.push(json!({ "row": r, "col": 2, "value": 8.0 + 0.25 * x }));
        xy_edits.push(json!({ "row": r, "col": 3, "value": 2.0 + 1.35 * x + (r % 3) as f64 * 0.03 }));
    }
    ok_cmd(&mut s_xy, "table.setCells", json!({ "sheet_id": "xy", "edits": xy_edits }));
    ok_cmd(&mut s_xy, "fit.run", json!({ "sheet_id": "lin-multi", "source_sheet_id": "xy", "kind": "linear", "selected_data_sets": [1, 3] }));
    ok_cmd(&mut s_xy, "fit.run", json!({ "sheet_id": "lin-one", "source_sheet_id": "xy", "kind": "linear", "selected_data_sets": [1] }));
    ok_cmd(&mut s_xy, "stats.run", json!({ "sheet_id": "anc", "source_sheet_id": "xy", "kind": "ancova" }));
    ok_cmd(
        &mut s_xy,
        "fit.run",
        json!({
            "sheet_id": "nl-two",
            "source_sheet_id": "xy",
            "kind": "straight_line",
            "selected_data_sets": [1, 3],
            "parameter_contrasts": {
                "family": { "VsControl": { "control_dataset_index": 1 } },
                "adjustment": "Holm",
                "prefer_profile_ci": false
            }
        }),
    );
    let lin_one_slope = scalar(&s_xy, "lin-one", "Slope", Some(1));
    let nl_bravo_slope = scalar(&s_xy, "nl-two", "Slope", Some(1));
    let nl_delta_slope = scalar(&s_xy, "nl-two", "Slope", Some(3));

    ok_cmd(&mut s_xy, "table.convertArchetype", json!({ "sheet_id": "xy", "target_kind": "MultipleVariables", "allow_lossy": true }));

    assert!(
        matches!(&rs(&s_xy, "lin-multi").status, ResultStatus::Failed { message, .. } if message.contains("MultipleVariables")),
        "F24: multi-Y linear regression must fail clearly on XY -> MV, got {:?}",
        rs(&s_xy, "lin-multi").status
    );
    assert!(
        matches!(&rs(&s_xy, "anc").status, ResultStatus::Failed { message, .. } if message.contains("MultipleVariables")),
        "F24: XY ANCOVA must fail clearly on XY -> MV, got {:?}",
        rs(&s_xy, "anc").status
    );
    assert_eq!(rs(&s_xy, "lin-one").status, ResultStatus::UpToDate);
    assert_eq!(rs(&s_xy, "lin-one").analysis.selected_data_sets, vec![0, 2]);
    assert_close(scalar(&s_xy, "lin-one", "Slope", Some(0)), lin_one_slope, 1e-6, "F24 XY -> MV single linear slope");
    assert_eq!(rs(&s_xy, "nl-two").status, ResultStatus::UpToDate);
    assert_close(scalar(&s_xy, "nl-two", "Slope", Some(0)), nl_bravo_slope, 1e-6, "F24 XY -> MV nonlinear Bravo slope");
    assert_close(scalar(&s_xy, "nl-two", "Slope", Some(1)), nl_delta_slope, 1e-6, "F24 XY -> MV nonlinear Delta slope");
    assert!(rs(&s_xy, "nl-two").tabs.iter().any(|t| t.id == "curve_parameter_contrasts"));

    // 2. Column -> XY: direct one-way ANOVA (incompatible with XY) fails clearly; descriptive stats on
    // columns excluding Alfa preserves exact means; chained SelectAndTransform keeps Bravo control (not Echo).
    let mut s_col = Session::new();
    ok_cmd(&mut s_col, "sheet.createData", json!({ "sheet_id": "d", "kind": "column", "cols": 5, "rows": 6 }));
    ok_cmd(&mut s_col, "table.setGroupTitles", json!({ "sheet_id": "d", "titles": ["Alfa", "Bravo", "Carla", "Delta", "Echo"] }));
    let col_edits: Vec<Value> =
        (0..6).flat_map(|r| (0..5).map(move |c| json!({ "row": r, "col": c, "value": value(r, [2, 0, 4, 1, 3][c], 0) }))).collect();
    ok_cmd(&mut s_col, "table.setCells", json!({ "sheet_id": "d", "edits": col_edits }));
    ok_cmd(
        &mut s_col,
        "stats.run",
        json!({ "sheet_id": "anova-with-x", "source_sheet_id": "d", "kind": "one_way_anova", "multiplicity": "bonferroni", "control_column": 1, "selected_data_sets": [0, 1, 3, 4] }),
    );
    ok_cmd(
        &mut s_col,
        "stats.run",
        json!({ "sheet_id": "desc-safe", "source_sheet_id": "d", "kind": "descriptive_stats", "selected_data_sets": [1, 3] }),
    );
    ok_cmd(&mut s_col, "stats.run", json!({ "sheet_id": "t-with-x", "source_sheet_id": "d", "kind": "unpaired_t", "selected_data_sets": [0, 1] }));
    ok_cmd(
        &mut s_col,
        "transform.run",
        json!({ "sheet_id": "part", "source_sheet_id": "d", "kind": "select_and_transform", "target_archetype": "Column", "selected_data_sets": [4, 1, 3] }),
    );
    ok_cmd(
        &mut s_col,
        "stats.run",
        json!({ "sheet_id": "part-ctrl", "source_sheet_id": "part", "kind": "one_way_anova", "multiplicity": "bonferroni", "control_column": 1 }),
    );
    let bravo_mean_before = scalar(&s_col, "desc-safe", "Mean", Some(1));
    let delta_mean_before = scalar(&s_col, "desc-safe", "Mean", Some(3));
    let part_before: Vec<(String, String, f64)> =
        rs(&s_col, "part-ctrl").pairwise_comparisons.iter().map(|c| (c.label_a.clone(), c.label_b.clone(), c.raw_p_or_q)).collect();

    ok_cmd(&mut s_col, "table.convertArchetype", json!({ "sheet_id": "d", "target_kind": "XY", "allow_lossy": true }));

    // Direct one-way ANOVA on Column -> XY is incompatible with XY and must fail clearly.
    assert!(
        matches!(&rs(&s_col, "anova-with-x").status, ResultStatus::Failed { message, .. } if message.contains("incompatible with converted XY")),
        "F24: direct one-way ANOVA must fail clearly on Column -> XY, got {:?}",
        rs(&s_col, "anova-with-x").status
    );
    // Unpaired t-test referencing col 0 (moved to X) must fail cleanly instead of comparing Bravo vs Carla.
    assert!(
        matches!(rs(&s_col, "t-with-x").status, ResultStatus::Failed { .. }),
        "F24: t-test referencing col 0 moved to X must fail cleanly, got {:?}",
        rs(&s_col, "t-with-x").status
    );
    // Descriptive stats excluding col 0 stays UpToDate with Bravo (0) and Delta (2) means preserved.
    let desc_after = rs(&s_col, "desc-safe");
    assert_eq!(desc_after.status, ResultStatus::UpToDate);
    assert_eq!(desc_after.analysis.selected_data_sets, vec![0, 2]);
    assert_close(scalar(&s_col, "desc-safe", "Mean", Some(0)), bravo_mean_before, 1e-12, "F24 Column -> XY Bravo mean");
    assert_close(scalar(&s_col, "desc-safe", "Mean", Some(2)), delta_mean_before, 1e-12, "F24 Column -> XY Delta mean");

    // Chained SelectAndTransform keeps Bravo as control (never Echo) and excludes prepended X Alfa.
    let part_after = rs(&s_col, "part-ctrl");
    assert_eq!(part_after.status, ResultStatus::UpToDate);
    assert_eq!(part_after.analysis.selected_data_sets, vec![1, 2, 3], "F24: part-ctrl must exclude prepended X column Alfa");
    assert!(part_after.pairwise_comparisons.iter().all(|c| c.label_b == "Bravo"));
    assert_eq!(part_after.pairwise_comparisons.len(), part_before.len());
    for (b, a) in part_before.iter().zip(part_after.pairwise_comparisons.iter()) {
        assert_eq!((&a.label_a, &a.label_b), (&b.0, &b.1));
        assert_close(a.raw_p_or_q, b.2, 1e-12, "F24 Column -> XY part-ctrl P");
    }

    // 3. XY -> Column: unselected descriptive stats excludes newly injected X column (col 0).
    let mut s_xyc = Session::new();
    ok_cmd(&mut s_xyc, "sheet.createData", json!({ "sheet_id": "xyc", "kind": "xy", "cols": 2, "rows": 5 }));
    ok_cmd(&mut s_xyc, "table.setTitles", json!({ "sheet_id": "xyc", "x_title": "Time", "titles": ["Alfa", "Bravo"] }));
    ok_cmd(&mut s_xyc, "table.setXCells", json!({ "sheet_id": "xyc", "start_row": 0, "values": [1, 2, 3, 4, 5] }));
    let xyc_edits: Vec<Value> = (0..5)
        .flat_map(|r| [json!({ "row": r, "col": 0, "value": 10.0 + r as f64 }), json!({ "row": r, "col": 1, "value": 25.0 + 1.5 * r as f64 })])
        .collect();
    ok_cmd(&mut s_xyc, "table.setCells", json!({ "sheet_id": "xyc", "edits": xyc_edits }));
    ok_cmd(&mut s_xyc, "stats.run", json!({ "sheet_id": "xyc-desc", "source_sheet_id": "xyc", "kind": "descriptive_stats" }));
    let alfa_m = scalar(&s_xyc, "xyc-desc", "Mean", Some(0));
    let bravo_m = scalar(&s_xyc, "xyc-desc", "Mean", Some(1));
    ok_cmd(&mut s_xyc, "table.convertArchetype", json!({ "sheet_id": "xyc", "target_kind": "Column", "allow_lossy": true }));
    let xyc_after = rs(&s_xyc, "xyc-desc");
    assert_eq!(xyc_after.status, ResultStatus::UpToDate);
    assert_eq!(xyc_after.analysis.selected_data_sets, vec![1, 2]);
    assert!(xyc_after.lookup_scalar("Mean", Some(0)).is_none(), "F24: injected X must not enter descriptive stats");
    assert_close(scalar(&s_xyc, "xyc-desc", "Mean", Some(1)), alfa_m, 1e-12, "F24 XY -> Column Alfa mean");
    assert_close(scalar(&s_xyc, "xyc-desc", "Mean", Some(2)), bravo_m, 1e-12, "F24 XY -> Column Bravo mean");

    // 4. MV -> XY: single numeric X/Y pair linear regression preserves slope; grouped regression fails clearly.
    let mut s_mv = Session::new();
    ok_cmd(&mut s_mv, "sheet.createData", json!({ "sheet_id": "mv2", "kind": "multiple_variables", "cols": 2, "rows": 6 }));
    ok_cmd(&mut s_mv, "table.setTitles", json!({ "sheet_id": "mv2", "titles": ["X", "Y"] }));
    let mv2_edits: Vec<Value> = (0..6)
        .flat_map(|r| {
            let x = (r + 1) as f64;
            [json!({ "row": r, "col": 0, "value": x }), json!({ "row": r, "col": 1, "value": 4.0 + 2.5 * x })]
        })
        .collect();
    ok_cmd(&mut s_mv, "table.setCells", json!({ "sheet_id": "mv2", "edits": mv2_edits }));
    ok_cmd(&mut s_mv, "fit.run", json!({ "sheet_id": "mv-lin", "source_sheet_id": "mv2", "kind": "linear", "selected_data_sets": [0, 1] }));
    let mv_slope_before = scalar(&s_mv, "mv-lin", "Slope", Some(0));
    ok_cmd(&mut s_mv, "table.convertArchetype", json!({ "sheet_id": "mv2", "target_kind": "XY", "allow_lossy": true }));
    assert_eq!(rs(&s_mv, "mv-lin").status, ResultStatus::UpToDate);
    assert_close(scalar(&s_mv, "mv-lin", "Slope", Some(0)), mv_slope_before, 1e-9, "F24 MV -> XY linear slope");
}

/// F25: `sheet.applyPipeline` and `table.importCsv` (`replace: true`) on non-MV tables match
/// columns by unique title first (keeping control `"Bravo"` on `"Bravo"` when a leading column
/// is inserted or columns are reordered) and fall back to positional matching with an explicit
/// warning when titles don't match or are ambiguous.
#[test]
fn f25_apply_pipeline_and_replace_csv_match_by_unique_title_and_warn_on_fallback() {
    // 1. `sheet.applyPipeline` on Column tables: unique-title match vs positional fallback.
    let mut sp = Session::new();
    ok_cmd(
        &mut sp,
        "table.importCsv",
        json!({
            "sheet_id": "donor",
            "archetype": "column",
            "csv": "Alfa,Bravo,Carla,Delta\n10,20,30,40\n11,22,31,42\n12,21,33,41\n13,23,32,43\n"
        }),
    );
    ok_cmd(
        &mut sp,
        "stats.run",
        json!({ "sheet_id": "d-ctrl", "source_sheet_id": "donor", "kind": "one_way_anova", "multiplicity": "bonferroni", "control_column": 1 }),
    );
    ok_cmd(&mut sp, "stats.run", json!({ "sheet_id": "d-tt", "source_sheet_id": "donor", "kind": "unpaired_t", "selected_data_sets": [1, 3] }));

    // Target with leading column inserted + reordered titles -> matched by unique title.
    ok_cmd(
        &mut sp,
        "table.importCsv",
        json!({
            "sheet_id": "t-shifted",
            "archetype": "column",
            "csv": "Lead,Delta,Alfa,Bravo,Carla\n1,40,10,20,30\n2,42,11,22,31\n3,41,12,21,33\n4,43,13,23,32\n"
        }),
    );
    let out_shifted = sp.execute("sheet.applyPipeline", json!({ "donor_sheet_id": "donor", "sheet_id": "t-shifted" })).unwrap();
    assert!(
        out_shifted.warnings.iter().any(|w| w.contains("Lead") && w.contains("4 to 5")),
        "F25 applyPipeline must warn on column count change naming Lead: {:?}",
        out_shifted.warnings
    );
    let shifted_ids: Vec<SheetId> =
        out_shifted.payload["result_sheet_ids"].as_array().unwrap().iter().map(|v| SheetId::new(v.as_str().unwrap())).collect();
    let shifted_anova = shifted_ids
        .iter()
        .find_map(|id| {
            let r = sp.document().result_sheet(id)?;
            matches!(r.analysis.kind, AnalysisKind::OneWayAnova(_)).then_some(r)
        })
        .unwrap();
    assert_eq!(shifted_anova.status, ResultStatus::UpToDate);
    assert!(
        shifted_anova.pairwise_comparisons.iter().all(|c| c.label_b == "Bravo"),
        "F25 applyPipeline control must stay on Bravo: {:?}",
        shifted_anova.pairwise_comparisons
    );
    let shifted_tt = shifted_ids
        .iter()
        .find_map(|id| {
            let r = sp.document().result_sheet(id)?;
            matches!(r.analysis.kind, AnalysisKind::TwoGroupComparison(_)).then_some(r)
        })
        .unwrap();
    assert_eq!(shifted_tt.analysis.selected_data_sets, vec![3, 1], "F25 applyPipeline t-test must match Bravo (3) vs Delta (1)");

    // Target with unrelated titles -> positional fallback with explicit warning naming remapped titles.
    ok_cmd(
        &mut sp,
        "table.importCsv",
        json!({
            "sheet_id": "t-diff",
            "archetype": "column",
            "csv": "Ctrl,Low,Mid,High\n10,20,30,40\n11,22,31,42\n12,21,33,41\n13,23,32,43\n"
        }),
    );
    let out_diff = sp.execute("sheet.applyPipeline", json!({ "donor_sheet_id": "donor", "sheet_id": "t-diff" })).unwrap();
    assert!(
        out_diff.warnings.iter().any(|w| w.contains("positional") && w.contains("Bravo") && w.contains("Low")),
        "F25 applyPipeline fallback must emit explicit warning naming old -> new titles: {:?}",
        out_diff.warnings
    );

    // 2. `table.importCsv` (`replace: true`) on non-MV Column table: unique-title match vs fallback.
    let mut sc = Session::new();
    ok_cmd(
        &mut sc,
        "table.importCsv",
        json!({
            "sheet_id": "d",
            "archetype": "column",
            "csv": "Alfa,Bravo,Carla,Delta\n10,20,30,40\n11,22,31,42\n12,21,33,41\n13,23,32,43\n"
        }),
    );
    ok_cmd(
        &mut sc,
        "stats.run",
        json!({ "sheet_id": "ctrl", "source_sheet_id": "d", "kind": "one_way_anova", "multiplicity": "bonferroni", "control_column": 1 }),
    );
    ok_cmd(&mut sc, "stats.run", json!({ "sheet_id": "tt", "source_sheet_id": "d", "kind": "unpaired_t", "selected_data_sets": [1, 3] }));
    let tt_diff_before = rs(&sc, "tt").pairwise_comparisons[0].estimate_diff.unwrap();

    // Replace CSV with an inserted leading column `NewLead` -> keeps Bravo as control and Bravo vs Delta t-test.
    let rep_match = sc
        .execute(
            "table.importCsv",
            json!({
                "sheet_id": "d",
                "archetype": "column",
                "replace": true,
                "csv": "NewLead,Alfa,Bravo,Carla,Delta\n1,10,20,30,40\n2,11,22,31,42\n3,12,21,33,41\n4,13,23,32,43\n"
            }),
        )
        .unwrap();
    assert!(
        rep_match.warnings.iter().any(|w| w.contains("NewLead") && w.contains("4 to 5")),
        "F25 replace CSV must warn on column count change naming NewLead: {:?}",
        rep_match.warnings
    );
    assert!(
        rs(&sc, "ctrl").pairwise_comparisons.iter().all(|c| c.label_b == "Bravo"),
        "F25 replace CSV must keep control on Bravo: {:?}",
        rs(&sc, "ctrl").pairwise_comparisons
    );
    assert_eq!(rs(&sc, "tt").analysis.selected_data_sets, vec![2, 4], "F25 replace CSV must keep t-test on Bravo (2) vs Delta (4)");
    assert_close(rs(&sc, "tt").pairwise_comparisons[0].estimate_diff.unwrap(), tt_diff_before, 1e-12, "F25 replace CSV t-test diff");

    // Replace CSV with non-matching titles -> falls back positionally with explicit warning.
    let rep_fb = sc
        .execute(
            "table.importCsv",
            json!({
                "sheet_id": "d",
                "archetype": "column",
                "replace": true,
                "csv": "G0,G1,G2,G3,G4\n1,10,20,30,40\n2,11,22,31,42\n3,12,21,33,41\n4,13,23,32,43\n"
            }),
        )
        .unwrap();
    assert!(
        rep_fb.warnings.iter().any(|w| w.contains("positional") && w.contains("Bravo") && w.contains("G2")),
        "F25 replace CSV fallback must emit explicit positional warning: {:?}",
        rep_fb.warnings
    );
    assert_eq!(rs(&sc, "ctrl").status, ResultStatus::UpToDate);
    assert!(rs(&sc, "ctrl").pairwise_comparisons.iter().all(|c| c.label_b == "G2"));
}

/// F24 (Blocking #2): Broken cross-archetype analyses (e.g. `Column -> XY` Bland-Altman whose
/// `column_b` moved to X) and analyses built on unmappable transforms (`Transpose` or pivoted
/// `SelectAndTransform`) must remain `Failed` after subsequent cell edits on the source table.
#[test]
fn f24_broken_conversions_and_unmappable_transforms_stay_failed_after_edits() {
    // 1. Column -> XY Bland-Altman with `column_b: 0` (Alfa moved to X) stays Failed after later cell edit.
    let mut s_ba = Session::new();
    ok_cmd(&mut s_ba, "sheet.createData", json!({ "sheet_id": "d", "kind": "column", "cols": 3, "rows": 6 }));
    ok_cmd(&mut s_ba, "table.setGroupTitles", json!({ "sheet_id": "d", "titles": ["Alfa", "Bravo", "Carla"] }));
    let ba_edits: Vec<Value> =
        (0..6).flat_map(|r| (0..3).map(move |c| json!({ "row": r, "col": c, "value": 10.0 + c as f64 * 4.0 + r as f64 }))).collect();
    ok_cmd(&mut s_ba, "table.setCells", json!({ "sheet_id": "d", "edits": ba_edits }));
    ok_cmd(&mut s_ba, "stats.run", json!({ "sheet_id": "ba", "source_sheet_id": "d", "kind": "bland_altman", "column_a": 1, "column_b": 0 }));
    assert_eq!(rs(&s_ba, "ba").status, ResultStatus::UpToDate);

    ok_cmd(&mut s_ba, "table.convertArchetype", json!({ "sheet_id": "d", "target_kind": "XY", "allow_lossy": true }));
    assert!(
        matches!(rs(&s_ba, "ba").status, ResultStatus::Failed { .. }),
        "F24: Bland-Altman with column_b moved to X must fail on Column -> XY, got {:?}",
        rs(&s_ba, "ba").status
    );
    ok_cmd(&mut s_ba, "table.setCell", json!({ "sheet_id": "d", "row": 0, "col": 0, "value": 99.0 }));
    assert!(
        matches!(rs(&s_ba, "ba").status, ResultStatus::Failed { .. }),
        "F24: broken Column -> XY Bland-Altman must NOT revive to UpToDate after a later cell edit, got {:?}",
        rs(&s_ba, "ba").status
    );

    // 2. Two-way ANOVA built on `Transpose` stays Failed after source `Grouped -> MV` conversion + later cell edit.
    let mut s_tr = Session::new();
    ok_cmd(&mut s_tr, "sheet.createData", json!({ "sheet_id": "g", "kind": "grouped", "cols": 3, "rows": 4, "replicates": 2 }));
    ok_cmd(&mut s_tr, "table.setGroupTitles", json!({ "sheet_id": "g", "titles": ["Alfa", "Bravo", "Carla"] }));
    ok_cmd(&mut s_tr, "table.setRowTitles", json!({ "sheet_id": "g", "titles": ["Quartz", "Topaz", "Beryl", "Mica"] }));
    let g_edits: Vec<Value> = (0..4)
        .flat_map(|r| (0..3).flat_map(move |c| (0..2).map(move |k| json!({ "row": r, "col": c, "subcol": k, "value": value(r, c, k) }))))
        .collect();
    ok_cmd(&mut s_tr, "table.setCells", json!({ "sheet_id": "g", "edits": g_edits }));
    ok_cmd(&mut s_tr, "transform.run", json!({ "sheet_id": "tr", "source_sheet_id": "g", "kind": "transpose" }));
    ok_cmd(
        &mut s_tr,
        "stats.run",
        json!({ "sheet_id": "tr-anova", "source_sheet_id": "tr", "kind": "two_way_anova", "multiplicity": "bonferroni", "control_column": 1 }),
    );
    assert_eq!(rs(&s_tr, "tr-anova").status, ResultStatus::UpToDate);

    ok_cmd(&mut s_tr, "table.convertArchetype", json!({ "sheet_id": "g", "target_kind": "MultipleVariables", "allow_lossy": true }));
    assert!(
        matches!(rs(&s_tr, "tr-anova").status, ResultStatus::Failed { .. }),
        "F24: TwoWayAnova on unmappable Transpose must fail on Grouped -> MV, got {:?}",
        rs(&s_tr, "tr-anova").status
    );
    ok_cmd(&mut s_tr, "table.setCell", json!({ "sheet_id": "g", "row": 0, "col": 2, "value": 42.0 }));
    assert!(
        matches!(rs(&s_tr, "tr-anova").status, ResultStatus::Failed { .. }),
        "F24: TwoWayAnova on unmappable Transpose must stay Failed after later cell edit, got {:?}",
        rs(&s_tr, "tr-anova").status
    );

    // 2b. One-way ANOVA built on `Transpose` of a Column table stays Failed after `Column -> XY` + later cell edit.
    let mut s_trc = Session::new();
    ok_cmd(&mut s_trc, "sheet.createData", json!({ "sheet_id": "c", "kind": "column", "cols": 4, "rows": 4 }));
    ok_cmd(&mut s_trc, "table.setGroupTitles", json!({ "sheet_id": "c", "titles": ["Alfa", "Bravo", "Carla", "Delta"] }));
    let c_edits: Vec<Value> = (0..4).flat_map(|r| (0..4).map(move |c| json!({ "row": r, "col": c, "value": value(r, c, 0) }))).collect();
    ok_cmd(&mut s_trc, "table.setCells", json!({ "sheet_id": "c", "edits": c_edits }));
    ok_cmd(&mut s_trc, "transform.run", json!({ "sheet_id": "trc", "source_sheet_id": "c", "kind": "transpose" }));
    ok_cmd(
        &mut s_trc,
        "stats.run",
        json!({ "sheet_id": "trc-anova", "source_sheet_id": "trc", "kind": "one_way_anova", "multiplicity": "bonferroni", "control_column": 1 }),
    );
    assert_eq!(rs(&s_trc, "trc-anova").status, ResultStatus::UpToDate);
    ok_cmd(&mut s_trc, "table.convertArchetype", json!({ "sheet_id": "c", "target_kind": "XY", "allow_lossy": true }));
    assert!(
        matches!(rs(&s_trc, "trc-anova").status, ResultStatus::Failed { .. }),
        "F24: OneWayAnova on unmappable Transpose must fail on Column -> XY, got {:?}",
        rs(&s_trc, "trc-anova").status
    );
    ok_cmd(&mut s_trc, "table.setCell", json!({ "sheet_id": "c", "row": 0, "col": 0, "value": 88.0 }));
    assert!(
        matches!(rs(&s_trc, "trc-anova").status, ResultStatus::Failed { .. }),
        "F24: OneWayAnova on unmappable Transpose must stay Failed after later cell edit, got {:?}",
        rs(&s_trc, "trc-anova").status
    );

    // 3. One-way ANOVA built on pivoted `SelectAndTransform` (MV -> Column) stays Failed after MV -> XY + later edit.
    let mut s_piv = Session::new();
    ok_cmd(&mut s_piv, "sheet.createData", json!({ "sheet_id": "mv", "kind": "multiple_variables", "cols": 3, "rows": 12 }));
    ok_cmd(&mut s_piv, "table.setTitles", json!({ "sheet_id": "mv", "titles": ["Dose", "X", "Y"] }));
    let doses = ["Vehicle", "Low", "High"];
    let piv_edits: Vec<Value> = (0..12)
        .flat_map(|r| {
            let d = r % 3;
            [
                json!({ "row": r, "col": 0, "value": doses[d] }),
                json!({ "row": r, "col": 1, "value": 1.0 + (r / 3) as f64 }),
                json!({ "row": r, "col": 2, "value": 10.0 + d as f64 * 5.0 + (r / 3) as f64 * 0.6 }),
            ]
        })
        .collect();
    ok_cmd(&mut s_piv, "table.setCells", json!({ "sheet_id": "mv", "edits": piv_edits }));
    ok_cmd(
        &mut s_piv,
        "transform.run",
        json!({
            "sheet_id": "piv",
            "source_sheet_id": "mv",
            "kind": "select_and_transform",
            "target_archetype": "Column",
            "roles": { "group": "Dose", "response": "Y" }
        }),
    );
    ok_cmd(
        &mut s_piv,
        "stats.run",
        json!({ "sheet_id": "piv-anova", "source_sheet_id": "piv", "kind": "one_way_anova", "multiplicity": "bonferroni", "control_column": 1 }),
    );
    assert_eq!(rs(&s_piv, "piv-anova").status, ResultStatus::UpToDate);

    ok_cmd(&mut s_piv, "table.convertArchetype", json!({ "sheet_id": "mv", "target_kind": "XY", "allow_lossy": true }));
    assert!(
        matches!(rs(&s_piv, "piv-anova").status, ResultStatus::Failed { .. }),
        "F24: OneWayAnova on pivoted SelectAndTransform must fail on MV -> XY, got {:?}",
        rs(&s_piv, "piv-anova").status
    );
    ok_cmd(&mut s_piv, "table.setCell", json!({ "sheet_id": "mv", "row": 0, "col": 0, "value": 77.0 }));
    assert!(
        matches!(rs(&s_piv, "piv-anova").status, ResultStatus::Failed { .. }),
        "F24: OneWayAnova on pivoted SelectAndTransform must stay Failed after later cell edit, got {:?}",
        rs(&s_piv, "piv-anova").status
    );
}

/// F25 (Blocking #3): Replacing a 3-column Grouped table `[Alfa, Bravo, Carla]` with a 4-column
/// reordered Grouped table `[Alfa, Carla, Bravo, Delta]` via `table.importCsv` (`replace: true`)
/// must preserve fixed-point two-way `preselected_pairs` (`[(0, 5)]`: `(Row0, Alfa)` vs `(Row1, Carla)`)
/// instead of letting `PreselectedCells::follow_size_change` overwrite `5` with `6` (`(Row1, Bravo)`).
#[test]
fn f25_grouped_replace_csv_preserves_fixed_point_preselected_pairs() {
    let mut s = Session::new();
    ok_cmd(
        &mut s,
        "table.importCsv",
        json!({
            "sheet_id": "g",
            "archetype": "grouped",
            "replicates": 2,
            "has_row_titles": true,
            "csv": "Row,Alfa,Alfa,Bravo,Bravo,Carla,Carla\nRow0,10,12,20,22,30,32\nRow1,15,17,25,27,40,42\n"
        }),
    );
    ok_cmd(
        &mut s,
        "stats.run",
        json!({
            "sheet_id": "tw",
            "source_sheet_id": "g",
            "kind": "two_way_anova",
            "multiplicity": "bonferroni",
            "comparison_family_mode": "preselected_pairs",
            "preselected_pairs": [[0, 5]]
        }),
    );
    let tw_before = rs(&s, "tw");
    assert_eq!(tw_before.status, ResultStatus::UpToDate);
    assert_eq!(tw_before.pairwise_comparisons.len(), 1);
    let pair_before = &tw_before.pairwise_comparisons[0];
    assert!(
        pair_before.label_a.contains("Row0")
            && pair_before.label_a.contains("Alfa")
            && pair_before.label_b.contains("Row1")
            && pair_before.label_b.contains("Carla"),
        "expected Row0/Alfa vs Row1/Carla before replace, got {} vs {}",
        pair_before.label_a,
        pair_before.label_b
    );
    let diff_before = pair_before.estimate_diff.unwrap();

    // Replace with 4-col `[Alfa, Carla, Bravo, Delta]`: Carla moves 2 -> 1, so `1 * 4 + 1 = 5` is a fixed point!
    ok_cmd(
        &mut s,
        "table.importCsv",
        json!({
            "sheet_id": "g",
            "archetype": "grouped",
            "replicates": 2,
            "has_row_titles": true,
            "replace": true,
            "csv": "Row,Alfa,Alfa,Carla,Carla,Bravo,Bravo,Delta,Delta\nRow0,10,12,30,32,20,22,50,52\nRow1,15,17,40,42,25,27,60,62\n"
        }),
    );
    let tw_after = rs(&s, "tw");
    assert_eq!(tw_after.status, ResultStatus::UpToDate);
    match &tw_after.analysis.kind {
        AnalysisKind::FactorialAnova(spec) => {
            assert_eq!(spec.preselected_pairs, vec![(0, 5)], "F25: fixed-point pair [(0, 5)] must not be shifted to [(0, 6)]");
        }
        other => panic!("expected FactorialAnova, got {other:?}"),
    }
    assert_eq!(tw_after.pairwise_comparisons.len(), 1);
    let pair_after = &tw_after.pairwise_comparisons[0];
    assert!(
        pair_after.label_a.contains("Row0")
            && pair_after.label_a.contains("Alfa")
            && pair_after.label_b.contains("Row1")
            && pair_after.label_b.contains("Carla"),
        "F25: pair must remain Row0/Alfa vs Row1/Carla (not Row1/Bravo), got {} vs {}",
        pair_after.label_a,
        pair_after.label_b
    );
    assert_close(pair_after.estimate_diff.unwrap(), diff_before, 1e-12, "F25 Grouped replace CSV pair diff");
}
