//! Guard tests for R34.8 and structural table-edit commands:
//! `table.deleteColumns` (`F4`, `F5`), `table.deleteRows` (`F6`), `table.reverseRows`,
//! `table.fillSeries` (`F19`, `F22`), `table.setSubcolumnMode` (`F16`), `table.setXyMode` (`F16`),
//! `table.setGroupedStructure`, `table.setColumnDesignHint`, `table.paste` / `table.pasteTranspose`
//! (`F17`), `table.recodeLevels` (`F18`), `table.setTitles` chained transforms (`F19`),
//! `table.importCsv` replace/append (`F14`), `table.simulateXy` overwrite (`F21`),
//! outbound `TerminalResultSheet` live links (`F12`), and paired `info.*` / `{{info:...}}` (`F15`).

use super::*;

/// F4: `table.deleteColumns` must fail dependent analyses (instead of silently rebinding to col 0
/// or converting vs-control/selected-pairs into all-pairs) whenever a referenced control, pair,
/// baseline, normalization anchor, or method-comparison column is deleted — while preserving
/// exact results when an unreferenced column is deleted.
///
/// Covers `BlandAltman`, `Normalize` (`ControlColumnMean`), `RemoveBaseline`, `OneWayAnova`
/// (`selected_data_sets` + `selected_pairs`), `Ancova`, `FactorialAnova`, `NestedComparison`, and
/// `NonlinearRegression` (`VsControl`). `OneWayAnova` `Dunnett` / `multiplicity.control_column` /
/// `selected_pairs` / explicit `selected_data_sets` and `NormalizeAnchor::Hooked` poisoning are
/// guarded in [`f4b_one_way_anova_and_normalize_hook_delete_columns_fail_naming_deleted_column`].
#[test]
fn f4_delete_columns_fails_instead_of_silently_rebinding_deleted_references() {
    // 1. Column table: pairs + Bland-Altman + Normalize(ControlColumnMean) + RemoveBaseline.
    let mut s = table("column", &["Alfa", "Bravo", "Carla", "Vehicle"], 7, 1);
    fill(&mut s, 7, 4, 1, |r, c, _| json!(value(r, [2, 0, 4, 1][c], 0)));
    run_all(
        &mut s,
        "stats.run",
        &[
            ("pairs", json!({ "kind": "one_way_anova", "selected_data_sets": [0, 2, 3], "multiplicity": "bonferroni", "selected_pairs": [[0, 3]] })),
            ("ba", json!({ "kind": "bland_altman", "column_a": 0, "column_b": 3 })),
        ],
    );
    run_all(
        &mut s,
        "transform.run",
        &[
            (
                "norm",
                json!({ "kind": "normalize", "selected_data_sets": [0, 2, 3], "zero_anchor": { "FixedValue": 0.0 }, "hundred_anchor": { "ControlColumnMean": { "column": 3 } } }),
            ),
            ("base", json!({ "kind": "remove_baseline", "selected_data_sets": [0, 2, 3], "baseline_columns": [3], "operation": "difference" })),
        ],
    );
    let before = look(&s);

    // Deleting an UNREFERENCED column (`Bravo`, col 1) preserves surviving columns and comparisons.
    ok_cmd(&mut s, "table.deleteColumns", json!({ "sheet_id": "d", "col": 1 }));
    for id in ["pairs", "ba"] {
        assert_eq!(difference(&before[id], &look(&s)[id]), None, "deleting unreferenced col changed `{id}`");
    }
    for id in ["norm", "base"] {
        assert_eq!(rs(&s, id).status, ResultStatus::UpToDate);
        let (Seen::Facts(b_map), Seen::Facts(a_map)) = (&before[id], &look(&s)[id]) else { panic!("expected facts for {id}") };
        for col_key in ["column Alfa", "column Carla", "column Vehicle"] {
            if let Some(old_vals) = b_map.get(col_key) {
                let new_vals = a_map.get(col_key).unwrap_or_else(|| panic!("{id} lost `{col_key}`"));
                assert!(
                    old_vals.len() == new_vals.len() && old_vals.iter().zip(new_vals).all(|(x, y)| close(*x, *y)),
                    "deleting unreferenced col changed `{id}` `{col_key}`: {old_vals:?} -> {new_vals:?}"
                );
            }
        }
    }

    // Deleting `"Vehicle"` (now col 2) must FAIL every analysis referencing it and warn naming `Vehicle`.
    let del_out = ok_cmd(&mut s, "table.deleteColumns", json!({ "sheet_id": "d", "col": 2 }));
    assert!(del_out.warnings.iter().any(|w| w.contains("Vehicle")), "F4: deleteColumns warning must name `Vehicle`: {:?}", del_out.warnings);
    for id in ["pairs", "ba", "norm", "base"] {
        assert!(
            matches!(rs(&s, id).status, ResultStatus::Failed { .. }),
            "F4: deleting referenced column `Vehicle` must mark `{id}` Failed (not silently rebind to col 0), got {:?}; warnings={:?}",
            rs(&s, id).status,
            del_out.warnings
        );
    }

    // 2. XY table: Ancova (Dunnett control) + NonlinearRegression (VsControl) poison & fail cleanly.
    let mut sx = table("xy", &["Alfa", "Bravo", "Vehicle"], 7, 1);
    ok_cmd(&mut sx, "table.setXCells", json!({ "sheet_id": "d", "start_row": 0, "values": [1, 2, 3, 4, 5, 6, 7] }));
    fill(&mut sx, 7, 3, 1, |r, c, _| json!(value(r, c, 0) + (r + 1) as f64 * (c + 1) as f64));
    ok_cmd(
        &mut sx,
        "stats.run",
        json!({ "sheet_id": "anc", "source_sheet_id": "d", "kind": "ancova", "multiplicity": "dunnett", "control_column": 2 }),
    );
    ok_cmd(
        &mut sx,
        "fit.run",
        json!({
            "sheet_id": "nl",
            "source_sheet_id": "d",
            "kind": "straight_line",
            "parameter_contrasts": {
                "family": { "VsControl": { "control_dataset_index": 2 } },
                "adjustment": "Holm",
                "prefer_profile_ci": false
            }
        }),
    );
    let del_xy = ok_cmd(&mut sx, "table.deleteColumns", json!({ "sheet_id": "d", "col": 2 }));
    assert!(del_xy.warnings.iter().any(|w| w.contains("Vehicle")), "F4(XY): warning must name `Vehicle`: {:?}", del_xy.warnings);
    assert!(matches!(rs(&sx, "anc").status, ResultStatus::Failed { .. }), "F4(XY): Ancova Dunnett control delete must fail");
    assert!(
        del_xy.warnings.iter().any(|w| w.contains("Vehicle") && w.contains("control_dataset_index")),
        "F4(XY): NonlinearRegression VsControl delete must warn naming `Vehicle`: {:?}",
        del_xy.warnings
    );
    let nl_res = rs(&sx, "nl");
    let nl_ctrl_idx = match &nl_res.analysis.kind {
        AnalysisKind::NonlinearRegression(nl) => match nl.parameter_contrasts.as_ref().map(|c| c.family) {
            Some(curvebook_doc::CurveContrastFamily::VsControl { control_dataset_index }) => control_dataset_index,
            other => panic!("F4(XY): expected VsControl family, got {other:?}"),
        },
        other => panic!("F4(XY): expected NonlinearRegression, got {other:?}"),
    };
    assert!(nl_ctrl_idx >= 2, "F4(XY): NonlinearRegression VsControl must poison deleted control (never rebind to 0..2), got {nl_ctrl_idx}");
    assert!(
        nl_res.tabs.iter().all(|t| t.id != "curve_parameter_contrasts"),
        "F4(XY): NonlinearRegression must omit curve_parameter_contrasts when control is deleted instead of rebinding"
    );
    assert!(
        matches!(nl_res.status, ResultStatus::Failed { .. }),
        "F4(XY): NonlinearRegression VsControl delete must mark result Failed, got {:?}",
        nl_res.status
    );

    // 3. Grouped table: FactorialAnova column control poisons & fails cleanly.
    let mut sg = table("grouped", &["Alfa", "Bravo", "Vehicle"], 2, 2);
    ok_cmd(&mut sg, "table.setRowTitles", json!({ "sheet_id": "d", "titles": ["R0", "R1"] }));
    fill(&mut sg, 2, 3, 2, |r, c, k| json!(value(r, c, k)));
    ok_cmd(
        &mut sg,
        "stats.run",
        json!({ "sheet_id": "fac", "source_sheet_id": "d", "kind": "two_way_anova", "control_factor": 1, "multiplicity": "dunnett", "control_column": 2 }),
    );
    let del_g = ok_cmd(&mut sg, "table.deleteColumns", json!({ "sheet_id": "d", "col": 2 }));
    assert!(del_g.warnings.iter().any(|w| w.contains("Vehicle")), "F4(Grouped): warning must name `Vehicle`: {:?}", del_g.warnings);
    assert!(matches!(rs(&sg, "fac").status, ResultStatus::Failed { .. }), "F4(Grouped): FactorialAnova control col delete must fail");

    // 4. Nested table: NestedComparison control poisons & fails cleanly.
    let mut sn = table("nested", &["Alfa", "Bravo", "Carla", "Vehicle"], 4, 2);
    fill(&mut sn, 4, 4, 2, |r, c, k| json!(value(r, c, k)));
    ok_cmd(
        &mut sn,
        "stats.run",
        json!({ "sheet_id": "nest", "source_sheet_id": "d", "kind": "nested_anova", "multiplicity": "dunnett", "control_column": 3 }),
    );
    let del_n = ok_cmd(&mut sn, "table.deleteColumns", json!({ "sheet_id": "d", "col": 3 }));
    assert!(del_n.warnings.iter().any(|w| w.contains("Vehicle")), "F4(Nested): warning must name `Vehicle`: {:?}", del_n.warnings);
    assert!(matches!(rs(&sn, "nest").status, ResultStatus::Failed { .. }), "F4(Nested): NestedComparison control col delete must fail");
}

/// F4b (Decision #2): `table.deleteColumns` must poison and mark `ResultStatus::Failed` (with
/// warnings naming the deleted column) for all four `OneWayAnova` and `NormalizeAnchor::Hooked`
/// references instead of clamping/dropping:
/// 1. `OneWayAnova` `Dunnett { control_column }` & `multiplicity.control_column`
/// 2. `OneWayAnova` `selected_pairs` (even when other surviving pairs remain)
/// 3. `OneWayAnova` explicit `selected_data_sets` (even when >= 3 columns survive)
/// 4. `NormalizeAnchor::Hooked(HookSource::ColumnTitleValue)`
#[test]
fn f4b_one_way_anova_and_normalize_hook_delete_columns_fail_naming_deleted_column() {
    let mut s = table("column", &["10", "20", "30", "40"], 7, 1);
    fill(&mut s, 7, 4, 1, |r, c, _| json!(value(r, [2, 0, 1, 3][c], 0)));
    run_all(
        &mut s,
        "stats.run",
        &[
            ("dunnett", json!({ "kind": "one_way_anova", "multiplicity": "dunnett", "control_column": 1 })),
            ("pairs", json!({ "kind": "one_way_anova", "multiplicity": "bonferroni", "selected_pairs": [[0, 1], [0, 3]] })),
            ("sel", json!({ "kind": "one_way_anova", "selected_data_sets": [0, 1, 2, 3] })),
        ],
    );
    ok_cmd(
        &mut s,
        "transform.run",
        json!({
            "sheet_id": "norm-hook",
            "source_sheet_id": "d",
            "kind": "normalize",
            "zero_anchor": { "Hooked": { "ColumnTitleValue": { "data_sheet_id": "d", "data_set_index": 1 } } },
            "hundred_anchor": { "Hooked": { "ColumnTitleValue": { "data_sheet_id": "d", "data_set_index": 3 } } }
        }),
    );
    for id in ["dunnett", "pairs", "sel", "norm-hook"] {
        assert_eq!(rs(&s, id).status, ResultStatus::UpToDate, "F4b precondition: `{id}` must start UpToDate");
    }

    let del = ok_cmd(&mut s, "table.deleteColumns", json!({ "sheet_id": "d", "col": 1 }));
    for (id, needle) in
        [("dunnett", "Dunnett control_column"), ("pairs", "selected_pairs"), ("sel", "selected_data_sets"), ("norm-hook", "ColumnTitleValue")]
    {
        assert!(
            del.warnings.iter().any(|w| w.contains("`20`") && w.contains(needle)),
            "F4b: deleteColumns warning for `{id}` must name deleted column `20` and `{needle}`: {:?}",
            del.warnings
        );
        assert!(
            matches!(rs(&s, id).status, ResultStatus::Failed { .. }),
            "F4b: deleting referenced column `20` must mark `{id}` Failed instead of clamping/shrinking/dropping, got {:?}",
            rs(&s, id).status
        );
    }
}

/// F5: `table.deleteColumns` preserves MV `NonlinearRegression` curve-indexed `selected_data_sets`,
/// remaps XY `Ancova` multiplicity with explicit `selected_data_sets`, and fails/preserves
/// unselected wide `TwoGroupComparison` / `RocCurve` / `MultipleRowTTests` cleanly.
#[test]
fn f5_delete_columns_preserves_mv_curves_xy_ancova_control_and_wide_defaults() {
    // (a) MV NonlinearRegression with curve-indexed selected_data_sets: deleting unrelated col 0
    // must NOT shift selected_data_sets [1] -> [0].
    let mut sm = table("multiple_variables", &["Extra", "X", "Y", "Group"], 12, 1);
    let mut edits = Vec::new();
    for r in 0..12 {
        let g = if r % 2 == 0 { "Vehicle" } else { "Drug" };
        let x = 1.0 + (r / 2) as f64;
        let y = if r % 2 == 0 { 2.0 + 0.8 * x } else { 5.0 + 3.4 * x };
        edits.push(json!({ "row": r, "col": 0, "value": 99.0 }));
        edits.push(json!({ "row": r, "col": 1, "value": x }));
        edits.push(json!({ "row": r, "col": 2, "value": y }));
        edits.push(json!({ "row": r, "col": 3, "value": g }));
    }
    ok_cmd(&mut sm, "table.setCells", json!({ "sheet_id": "d", "edits": edits }));
    ok_cmd(
        &mut sm,
        "fit.run",
        json!({
            "sheet_id": "mv-fit",
            "source_sheet_id": "d",
            "kind": "straight_line",
            "mv_x_columns": [1],
            "mv_y_column": 2,
            "mv_group_columns": [3],
            "selected_data_sets": [1]
        }),
    );
    let first_slope = |s: &Session| {
        rs(s, "mv-fit").scalars.iter().find(|e| e.key.starts_with("Slope")).map(|e| e.value).expect("mv-fit must report a Slope scalar")
    };
    let slope_before = first_slope(&sm);
    ok_cmd(&mut sm, "table.deleteColumns", json!({ "sheet_id": "d", "col": 0 }));
    assert_eq!(rs(&sm, "mv-fit").status, ResultStatus::UpToDate);
    assert_eq!(
        rs(&sm, "mv-fit").analysis.selected_data_sets,
        vec![1],
        "F5(a): deleting unrelated MV col 0 must not shift curve-indexed selected_data_sets [1] -> [0]"
    );
    let slope_after = first_slope(&sm);
    assert!(close(slope_before, slope_after), "F5(a): Drug curve slope drifted {slope_before} -> {slope_after}");

    // (b) XY Ancova with explicit selected_data_sets [0, 1, 2, 3] and Dunnett control = 2 ("Carla"):
    // deleting col 0 ("Alfa") must keep "Carla" as control (never shift to "Delta"!).
    let mut sx = table("xy", &["Alfa", "Bravo", "Carla", "Delta"], 8, 1);
    ok_cmd(&mut sx, "table.setXCells", json!({ "sheet_id": "d", "start_row": 0, "values": [1, 2, 3, 4, 5, 6, 7, 8] }));
    fill(&mut sx, 8, 4, 1, |r, c, _| json!(value(r, [2, 0, 3, 1][c], 0) + (r + 1) as f64 * 1.2));
    ok_cmd(
        &mut sx,
        "stats.run",
        json!({
            "sheet_id": "xy-anc",
            "source_sheet_id": "d",
            "kind": "ancova",
            "selected_data_sets": [0, 1, 2, 3],
            "multiplicity": "bonferroni",
            "control_column": 2
        }),
    );
    assert!(rs(&sx, "xy-anc").pairwise_comparisons.iter().all(|c| c.label_a == "Carla" || c.label_b == "Carla"));
    ok_cmd(&mut sx, "table.deleteColumns", json!({ "sheet_id": "d", "col": 0 }));
    assert_eq!(rs(&sx, "xy-anc").status, ResultStatus::UpToDate, "F5(b): XY ANCOVA must stay UpToDate after deleting Alfa");
    assert!(
        rs(&sx, "xy-anc").pairwise_comparisons.iter().all(|c| c.label_a == "Carla" || c.label_b == "Carla"),
        "F5(b): XY ANCOVA control shifted away from `Carla`: {:?}",
        rs(&sx, "xy-anc").pairwise_comparisons
    );

    // (c) Wide 3-col Column table with unselected TwoGroupComparison & ROC (implicitly Alfa vs Bravo):
    // deleting col 0 ("Alfa") must fail instead of silently shifting to Bravo vs Carla.
    let mut sw = table("column", &["Alfa", "Bravo", "Carla"], 8, 1);
    fill(&mut sw, 8, 3, 1, |r, c, _| json!(value(r, [2, 0, 4][c], 0)));
    run_all(&mut sw, "stats.run", &[("tt", json!({ "kind": "unpaired_t" })), ("roc", json!({ "kind": "roc" }))]);
    ok_cmd(&mut sw, "table.deleteColumns", json!({ "sheet_id": "d", "col": 0 }));
    for id in ["tt", "roc"] {
        assert!(
            matches!(rs(&sw, id).status, ResultStatus::Failed { .. }),
            "F5(c): deleting implicit col 0 (`Alfa`) must mark unselected `{id}` Failed rather than comparing Bravo vs Carla, got {:?}",
            rs(&sw, id).status
        );
    }
}

/// F6: `table.deleteRows` preserves surviving Grouped control/pairs when an unreferenced row is
/// deleted, and fails instead of silently resetting to row 0 or all-pairs when a referenced
/// Grouped control row, chosen pair, or Contingency NNT treatment row is deleted.
#[test]
fn f6_delete_rows_preserves_surviving_rows_and_fails_on_deleted_control_or_pair() {
    // 1. Grouped two-way ANOVA: deleting an unreferenced row keeps control `High` intact;
    // deleting `High` itself must fail instead of silently switching control to `Ctrl`.
    let mut s = table("grouped", &["Alfa", "Bravo"], 4, 3);
    ok_cmd(&mut s, "table.setRowTitles", json!({ "sheet_id": "d", "titles": ["DropMe", "Ctrl", "Low", "High"] }));
    fill(&mut s, 4, 2, 3, |r, c, k| json!(value(r, c, k)));
    run_all(
        &mut s,
        "stats.run",
        &[
            ("ctrl", json!({ "kind": "two_way_anova", "control_factor": 0, "multiplicity": "bonferroni", "control_column": 3 })),
            ("pairs", json!({ "kind": "two_way_anova", "control_factor": 0, "multiplicity": "bonferroni", "selected_pairs": [[1, 3]] })),
            (
                "pre",
                json!({
                    "kind": "two_way_anova",
                    "multiplicity": "bonferroni",
                    "comparison_family_mode": "preselected_pairs",
                    "preselected_pairs": [[2, 7]]
                }),
            ),
        ],
    );
    // Delete unreferenced row 0 (`DropMe`) -> `High` stays control!
    ok_cmd(&mut s, "table.deleteRows", json!({ "sheet_id": "d", "rows": [0] }));
    assert_eq!(rs(&s, "ctrl").status, ResultStatus::UpToDate);
    assert!(
        rs(&s, "ctrl").pairwise_comparisons.iter().all(|c| c.label_a.contains("High") || c.label_b.contains("High")),
        "deleting unreferenced row must keep `High` as control: {:?}",
        rs(&s, "ctrl").pairwise_comparisons
    );

    // Delete `High` (now row 2) -> ctrl, pairs, and pre must FAIL (never silently rebind to `Ctrl`).
    ok_cmd(&mut s, "table.deleteRows", json!({ "sheet_id": "d", "rows": [2] }));
    for id in ["ctrl", "pairs", "pre"] {
        assert!(
            matches!(rs(&s, id).status, ResultStatus::Failed { .. }),
            "F6: deleting referenced row `High` must mark `{id}` Failed instead of resetting to row 0, got {:?}",
            rs(&s, id).status
        );
    }

    // 2. Contingency NNT treatment row deleted on a 2x2 table -> must poison & fail naming `High`
    // instead of silently reverting to row 0.
    let mut sc = table("contingency", &["Sick", "Well"], 2, 1);
    ok_cmd(&mut sc, "table.setRowTitles", json!({ "sheet_id": "d", "titles": ["Placebo", "High"] }));
    fill(&mut sc, 2, 2, 1, |r, c, _| json!([[10, 30], [28, 12]][r][c]));
    ok_cmd(
        &mut sc,
        "stats.run",
        json!({ "sheet_id": "nnt", "source_sheet_id": "d", "kind": "chi_square", "nnt_treatment_row": 1, "nnt_outcome_column": 0 }),
    );
    assert_eq!(rs(&sc, "nnt").status, ResultStatus::UpToDate);
    let ct_del = ok_cmd(&mut sc, "table.deleteRows", json!({ "sheet_id": "d", "rows": [1] }));
    assert!(ct_del.warnings.iter().any(|w| w.contains("High")), "F6: Contingency deleteRows warning must name `High`: {:?}", ct_del.warnings);
    assert!(
        matches!(rs(&sc, "nnt").status, ResultStatus::Failed { .. }),
        "F6: deleting Contingency nnt_treatment_row must mark analysis Failed instead of reverting to row 0, got {:?}",
        rs(&sc, "nnt").status
    );
}

/// `table.reverseRows`, `table.setGroupedStructure`, and `table.setColumnDesignHint` preserve
/// every named comparison, control, bracket, and curve across Grouped, XY, Survival, Contingency,
/// MV, and Column tables.
#[test]
fn reverse_rows_and_retroactive_table_options_preserve_named_groups() {
    // 1. table.reverseRows across Grouped, XY, Survival, Contingency, and MV worlds.
    for mut world in [
        worlds_groups::grouped_world(),
        worlds_xy_mv::xy_world(),
        worlds_xy_mv::survival_world(),
        worlds_groups::contingency_world(),
        worlds_xy_mv::variables_world(),
    ] {
        let before = look(&world.base);
        ok_cmd(&mut world.base, "table.reverseRows", json!({ "sheet_id": "d" }));
        let probs = compare_all(&before, &look(&world.base), difference);
        assert!(probs.is_empty(), "table.reverseRows broke `{}`: {probs:?}", world.name);
        // Partial-slice reversal (rows 0..=1) must also preserve every named comparison.
        ok_cmd(&mut world.base, "table.reverseRows", json!({ "sheet_id": "d", "start_row": 0, "end_row": 1 }));
        let probs2 = compare_all(&before, &look(&world.base), difference);
        assert!(probs2.is_empty(), "table.reverseRows slice 0..=1 broke `{}`: {probs2:?}", world.name);
    }

    // 2. table.setGroupedStructure (three_way_grouping & row_numeric_spacing).
    let mut sg = worlds_groups::grouped_world().base;
    let before_g = look(&sg);
    ok_cmd(
        &mut sg,
        "table.setGroupedStructure",
        json!({
            "sheet_id": "d",
            "row_numeric_spacing": [0.0, 2.0, 5.0, 10.0],
            "three_way_grouping": {
                "factor_1_name": "Genotype",
                "factor_1_levels": ["WT", "KO"],
                "factor_2_name": "Drug",
                "factor_2_levels": ["Veh", "Trt"]
            }
        }),
    );
    assert_eq!(difference(&before_g["row-control"], &look(&sg)["row-control"]), None);
    assert_eq!(difference(&before_g["tukey"], &look(&sg)["tukey"]), None);
    ok_cmd(&mut sg, "table.reverseRows", json!({ "sheet_id": "d" }));
    assert_eq!(difference(&before_g["row-control"], &look(&sg)["row-control"]), None);

    // 3. table.setColumnDesignHint preserves named comparisons.
    let mut sc = worlds_groups::column_world().base;
    let before_c = look(&sc);
    ok_cmd(&mut sc, "table.setColumnDesignHint", json!({ "sheet_id": "d", "design_hint": "PairedRepeatedMeasures" }));
    assert_eq!(compare_all(&before_c, &look(&sc), difference), Vec::new());
}

/// F12: Outbound `TerminalResultSheet` live links must track their named dataset column across
/// `table.insertColumn` and `table.deleteColumns` on the root data sheet.
#[test]
fn f12_outbound_terminal_result_live_links_track_named_columns_across_insert_and_delete() {
    let mut s = table("column", &["Alfa", "Bravo", "Carla"], 6, 1);
    fill(&mut s, 6, 3, 1, |r, c, _| json!(10.0 * (c + 1) as f64 + r as f64));
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "desc", "source_sheet_id": "d", "kind": "descriptive_stats" }));
    let carla_mean = rs(&s, "desc").lookup_scalar("Mean", Some(2)).unwrap();
    let tab_id = rs(&s, "desc").tabs[0].id.clone();
    let mean_row = rs(&s, "desc").tabs[0].row_labels.iter().position(|l| l.eq_ignore_ascii_case("Mean")).expect("Mean row");
    let carla_col = rs(&s, "desc").tabs[0].column_headers.iter().position(|h| h == "Carla").expect("Carla header");

    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "dst", "kind": "column", "cols": 1, "rows": 1 }));
    ok_cmd(
        &mut s,
        "table.pasteLink",
        json!({
            "target_sheet_id": "dst",
            "source_sheet_id": "desc",
            "source_kind": "terminal_result",
            "tab_id": tab_id,
            "source_range": {
                "start": { "row": mean_row, "col": carla_col, "subcol": 0 },
                "end": { "row": mean_row, "col": carla_col, "subcol": 0 }
            }
        }),
    );
    let linked_before = cell_num(&s, "dst", 0, 0, 0).expect("linked Carla mean");
    assert!(close(linked_before, carla_mean), "expected Carla mean {carla_mean}, got {linked_before}");

    // Insert col 0 (`Lead`) and fill with 900s -> linked cell must STILL read Carla's mean.
    ok_cmd(&mut s, "table.insertColumn", json!({ "sheet_id": "d", "at_col": 0, "title": "Lead" }));
    let fill_lead: Vec<Value> = (0..6).map(|r| json!({ "row": r, "col": 0, "value": 900.0 + r as f64 })).collect();
    ok_cmd(&mut s, "table.setCells", json!({ "sheet_id": "d", "edits": fill_lead }));
    let after_insert = cell_num(&s, "dst", 0, 0, 0).expect("linked Carla mean after insert");
    assert!(close(after_insert, carla_mean), "F12: insertColumn(0) shifted TerminalResultSheet link from Carla ({carla_mean}) to {after_insert}");

    // Delete col 1 (`Alfa`) -> linked cell must STILL read Carla's mean.
    ok_cmd(&mut s, "table.deleteColumns", json!({ "sheet_id": "d", "col": 1 }));
    let after_delete = cell_num(&s, "dst", 0, 0, 0).expect("linked Carla mean after delete");
    assert!(close(after_delete, carla_mean), "F12: deleteColumns(1) shifted TerminalResultSheet link from Carla ({carla_mean}) to {after_delete}");
}

/// F14: `table.importCsv` (`replace: true`) must remap Grouped row-title reorderings, handle
/// archetype changes without silently keeping incompatible analyses, and remap `AppendColumns`
/// for unselected `multiple_row_t_tests`.
#[test]
fn f14_import_csv_replace_remaps_grouped_rows_invalidates_archetype_change_and_remaps_append_cols() {
    // (a) Grouped replace CSV with swapped row titles (`Ctrl` / `Treated`) keeps control on `Ctrl`.
    let mut sg = Session::new();
    ok_cmd(
        &mut sg,
        "table.importCsv",
        json!({
            "sheet_id": "g",
            "archetype": "grouped",
            "replicates": 2,
            "has_row_titles": true,
            "csv": "Row,Alfa,Alfa,Bravo,Bravo\nCtrl,10,12,20,22\nTreated,30,32,40,42\n"
        }),
    );
    ok_cmd(
        &mut sg,
        "stats.run",
        json!({ "sheet_id": "tw", "source_sheet_id": "g", "kind": "two_way_anova", "control_factor": 0, "multiplicity": "bonferroni", "control_column": 0 }),
    );
    assert!(rs(&sg, "tw").pairwise_comparisons.iter().all(|c| c.label_b.contains("Ctrl") || c.label_a.contains("Ctrl")));
    let diff_before = rs(&sg, "tw").pairwise_comparisons[0].estimate_diff.unwrap();

    ok_cmd(
        &mut sg,
        "table.importCsv",
        json!({
            "sheet_id": "g",
            "archetype": "grouped",
            "replicates": 2,
            "has_row_titles": true,
            "replace": true,
            "csv": "Row,Alfa,Alfa,Bravo,Bravo\nTreated,30,32,40,42\nCtrl,10,12,20,22\n"
        }),
    );
    assert_eq!(rs(&sg, "tw").status, ResultStatus::UpToDate);
    assert!(
        rs(&sg, "tw").pairwise_comparisons.iter().all(|c| c.label_b.contains("Ctrl")),
        "F14(a): replace CSV with swapped Grouped rows must keep `Ctrl` as control (label_b), got {:?}",
        rs(&sg, "tw").pairwise_comparisons
    );
    assert!(
        close(rs(&sg, "tw").pairwise_comparisons[0].estimate_diff.unwrap(), diff_before),
        "F14(a): estimate_diff sign/value flipped on swapped row titles"
    );

    // (b) Replace CSV changing archetype Column -> XY must mark incompatible OneWayAnova Failed.
    let mut sa = table("column", &["Alfa", "Bravo", "Carla"], 5, 1);
    fill(&mut sa, 5, 3, 1, |r, c, _| json!(value(r, c, 0)));
    ok_cmd(
        &mut sa,
        "stats.run",
        json!({ "sheet_id": "anova", "source_sheet_id": "d", "kind": "one_way_anova", "multiplicity": "bonferroni", "control_column": 1 }),
    );
    assert_eq!(rs(&sa, "anova").status, ResultStatus::UpToDate);
    ok_cmd(
        &mut sa,
        "table.importCsv",
        json!({
            "sheet_id": "d",
            "archetype": "xy",
            "replace": true,
            "csv": "X,Alfa,Bravo\n1,10,20\n2,12,24\n3,15,28\n4,18,31\n5,21,35\n"
        }),
    );
    assert!(
        matches!(rs(&sa, "anova").status, ResultStatus::Failed { .. }),
        "F14(b): replace CSV changing Column -> XY must fail incompatible OneWayAnova, got {:?}",
        rs(&sa, "anova").status
    );

    // (c) AppendColumns via table.importCsv must pin unselected multiple_row_t_tests columns.
    let mut sr = table("column", &["A1", "A2", "B1", "B2"], 4, 1);
    fill(&mut sr, 4, 4, 1, |r, c, _| json!(value(r, c, 0)));
    ok_cmd(&mut sr, "stats.run", json!({ "sheet_id": "rt", "source_sheet_id": "d", "kind": "multiple_row_t_tests" }));
    let before_rt = result_facts(sr.document(), rs(&sr, "rt"));
    ok_cmd(
        &mut sr,
        "table.importCsv",
        json!({
            "sheet_id": "d",
            "mode": "append_columns",
            "has_header": true,
            "csv": "Extra1,Extra2\n900,910\n905,915\n910,920\n915,925\n"
        }),
    );
    assert_eq!(
        rs(&sr, "rt").analysis.selected_data_sets,
        vec![0, 1, 2, 3],
        "F14(c): importCsv append_columns must pin original 4 columns on unselected multiple_row_t_tests"
    );
    assert_eq!(difference(&before_rt, &result_facts(sr.document(), rs(&sr, "rt"))), None);
}

/// F15: Paired `info.*` sheets and unscoped `{{info:Key}}` hooks must stay bound to their paired
/// sheet across table edits and NEVER silently leak constants from another sheet's `InfoSheet`
/// when unpaired or deleted.
#[test]
fn f15_paired_info_sheets_and_unscoped_info_hooks_never_leak_wrong_sheet_constants() {
    let mut s = Session::new();
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "d0", "kind": "column", "cols": 2, "rows": 4 }));
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "d1", "kind": "column", "cols": 2, "rows": 4 }));
    ok_cmd(&mut s, "table.setGroupTitles", json!({ "sheet_id": "d1", "titles": ["Alfa", "Bravo"] }));
    ok_cmd(
        &mut s,
        "table.setCells",
        json!({ "sheet_id": "d1", "edits": [{ "row": 0, "col": 0, "value": 10.0 }, { "row": 0, "col": 1, "value": 20.0 }] }),
    );

    ok_cmd(&mut s, "info.create", json!({ "sheet_id": "info-1", "linked_data_sheet_id": "d0", "preseeded": false }));
    ok_cmd(&mut s, "info.setConstant", json!({ "sheet_id": "info-1", "name": "Kd", "value": "1.111" }));
    ok_cmd(&mut s, "info.create", json!({ "sheet_id": "info-2", "linked_data_sheet_id": "d1", "preseeded": false }));
    ok_cmd(&mut s, "info.setConstant", json!({ "sheet_id": "info-2", "name": "Kd", "value": "99.999" }));

    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "g1", "data_sheet_id": "d1", "kind": "column" }));
    ok_cmd(&mut s, "graph.addAnnotation", json!({ "sheet_id": "g1", "kind": "text", "text": "Kd={{info:Kd}}", "x_pt": 40, "y_pt": 40 }));

    let svg_paired = ok_cmd(&mut s, "graph.exportSvg", json!({ "sheet_id": "g1" })).payload["svg"].as_str().unwrap().to_owned();
    assert!(svg_paired.contains("99.999") && !svg_paired.contains("1.111"), "paired info hook should show 99.999");

    // Layout edits on d1 preserve paired info hook resolution.
    ok_cmd(&mut s, "table.insertColumn", json!({ "sheet_id": "d1", "at_col": 0, "title": "Lead" }));
    let svg_after_edit = ok_cmd(&mut s, "graph.exportSvg", json!({ "sheet_id": "g1" })).payload["svg"].as_str().unwrap().to_owned();
    assert!(svg_after_edit.contains("99.999") && !svg_after_edit.contains("1.111"), "table edit must keep paired info hook on 99.999");

    // Unpairing d1 from info-2 must NOT silently fall back to info-1 (`1.111`, paired to d0)!
    ok_cmd(&mut s, "info.linkToDataSheet", json!({ "data_sheet_id": "d1", "info_sheet_id": null }));
    let svg_unpaired = ok_cmd(&mut s, "graph.exportSvg", json!({ "sheet_id": "g1" })).payload["svg"].as_str().unwrap().to_owned();
    assert!(!svg_unpaired.contains("1.111"), "F15: unpairing d1 from info-2 must NOT silently render info-1's constant `1.111` (paired to d0)");
}

/// F16: `table.setSubcolumnMode` (growing `new_k > old_k` live links + shrinking `eliminated_outliers`)
/// and `table.setXyMode` (`x_mode` width change on `import_layout` live links) must guard links
/// and prune out-of-bounds outlier subcolumns.
#[test]
fn f16_set_subcolumn_mode_and_set_xy_mode_guard_live_links_and_prune_outliers() {
    // (a) Growing Single -> RawReplicates(3) on XY table with multi-column incoming live link must
    // detach/guard instead of silently packing 3 columns into col 0's 3 subcolumns on refresh.
    let mut s = Session::new();
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "src", "kind": "xy", "cols": 3, "rows": 3 }));
    ok_cmd(&mut s, "table.setGroupTitles", json!({ "sheet_id": "src", "titles": ["Alfa", "Bravo", "Carla"] }));
    ok_cmd(&mut s, "table.setXCells", json!({ "sheet_id": "src", "start_row": 0, "values": [1, 2, 3] }));
    let src_edits: Vec<Value> =
        (0..3).flat_map(|r| (0..3).map(move |c| json!({ "row": r, "col": c, "value": 10.0 * (c + 1) as f64 + r as f64 }))).collect();
    ok_cmd(&mut s, "table.setCells", json!({ "sheet_id": "src", "edits": src_edits }));
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "dst", "kind": "xy", "cols": 3, "rows": 3 }));
    ok_cmd(&mut s, "table.pasteLink", json!({ "target_sheet_id": "dst", "source_sheet_id": "src" }));
    assert_eq!(cell_num(&s, "dst", 0, 1, 0), Some(20.0));

    // With allow_lossy, growing subcolumns on a multi-column linked table must detach the link
    // instead of packing col 0/1/2 into col 0 subcols 0/1/2 on the next refresh.
    ok_cmd(&mut s, "table.setSubcolumnMode", json!({ "sheet_id": "dst", "subcolumn_mode": "raw_replicates", "replicates": 3, "allow_lossy": true }));
    ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "src", "row": 0, "col": 0, "value": 11.0 }));
    assert!(
        ds(&s, "dst").linked_regions.is_empty() || cell_num(&s, "dst", 0, 1, 0) == Some(20.0),
        "F16(a): growing subcolumns with multi-column pasteLink must detach link or keep col 1 = 20.0, got col0_sub1={:?} col1_sub0={:?}",
        cell_num(&s, "dst", 0, 0, 1),
        cell_num(&s, "dst", 0, 1, 0)
    );

    // (b) Shrinking RawReplicates(3) -> RawReplicates(1) prunes eliminated_outliers with subcol >= 1
    // even on frozen ResultSheets (not overwritten by recalc).
    let mut so = table("grouped", &["Alfa", "Bravo"], 3, 3);
    fill(&mut so, 3, 2, 3, |r, c, k| json!(value(r, c, k)));
    ok_cmd(&mut so, "stats.run", json!({ "sheet_id": "desc", "source_sheet_id": "d", "kind": "descriptive_stats" }));
    ok_cmd(&mut so, "sheet.freeze", json!({ "sheet_id": "desc" }));
    {
        let mut doc = so.document().clone();
        doc.result_sheet_mut(&SheetId::new("desc")).unwrap().eliminated_outliers.push(SourceCellId {
            sheet_id: SheetId::new("d"),
            row: 0,
            col: 0,
            subcol: 2,
        });
        so = Session::from_document(doc);
    }
    ok_cmd(&mut so, "table.setSubcolumnMode", json!({ "sheet_id": "d", "subcolumn_mode": "raw_replicates", "replicates": 1, "allow_lossy": true }));
    assert!(
        rs(&so, "desc").eliminated_outliers.iter().all(|c| c.subcol == 0),
        "F16(b): shrinking subcolumns must prune eliminated_outliers with subcol >= new_k, got {:?}",
        rs(&so, "desc").eliminated_outliers
    );

    // (c) table.setXyMode changing x_mode width (`numbers` -> `error_bars`, width 1 -> 2) with an
    // active `import_layout: true` incoming live link must fail with Conflict instead of shifting
    // Y0 into X_SD on refresh, while same-width changes (`elapsed_time`, width 1 -> 1) stay allowed.
    let mut sx = Session::new();
    ok_cmd(&mut sx, "sheet.createData", json!({ "sheet_id": "xy", "kind": "xy", "cols": 2, "rows": 3 }));
    {
        let mut doc = sx.document().clone();
        doc.data_sheet_mut(&SheetId::new("xy")).unwrap().linked_regions.push(LinkedDataRegion::new(
            "xy-layout-link",
            ImportLinkSpec {
                source: LinkSource::ExternalDelimitedFile {
                    path: String::from("xy.csv"),
                    relative_path: None,
                    delimiter: ',',
                    decimal_separator: '.',
                },
                filter: ImportFilterSpec::default(),
                placement: ImportPlacementSpec {
                    mode: PlacementMode::Overwrite,
                    anchor: CellCoord::new(0, 0, 0),
                    import_layout: true,
                    ..ImportPlacementSpec::default()
                },
            },
            SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(2, 1, 0)),
            String::from("xy-import"),
            None,
        ));
        sx = Session::from_document(doc);
    }
    let err = err_cmd(&mut sx, "table.setXyMode", json!({ "sheet_id": "xy", "x_mode": "error_bars" }));
    assert_eq!(err.code, ErrorCode::Conflict, "F16(c): width-changing setXyMode with import_layout link must return Conflict, got {err}");
    assert!(err.message().contains("xy-layout-link"), "F16(c): Conflict message must name link: {}", err.message());
    ok_cmd(&mut sx, "table.setXyMode", json!({ "sheet_id": "xy", "x_mode": "elapsed_time" }));
}

/// F17: `table.paste` and `table.pasteTranspose` with `propagate_title_header: true` must
/// propagate MV variable renames into calculated variables and remap `AppendColumns` for
/// unselected `multiple_row_t_tests`.
#[test]
fn f17_paste_and_paste_transpose_propagate_mv_renames_and_remap_appended_columns() {
    // (a) pasteTranspose with propagate_title_header renames MV `Dose` -> `Conc` and updates calc formula.
    let mut sm = table("multiple_variables", &["Dose", "Resp"], 3, 1);
    ok_cmd(
        &mut sm,
        "table.setCells",
        json!({
            "sheet_id": "d",
            "edits": [
                { "row": 0, "col": 0, "value": 1.0 }, { "row": 0, "col": 1, "value": 10.0 },
                { "row": 1, "col": 0, "value": 2.0 }, { "row": 1, "col": 1, "value": 20.0 },
                { "row": 2, "col": 0, "value": 3.0 }, { "row": 2, "col": 1, "value": 30.0 }
            ]
        }),
    );
    ok_cmd(&mut sm, "table.setCalculatedVariable", json!({ "sheet_id": "d", "title": "DoubleDose", "formula": "[Dose] * 2" }));
    assert_eq!(cell_num(&sm, "d", 1, 2, 0), Some(4.0));

    ok_cmd(
        &mut sm,
        "table.pasteTranspose",
        json!({
            "sheet_id": "d",
            "rows": [["Conc", 5.0, 6.0, 7.0], ["Resp", 10.0, 20.0, 30.0]],
            "propagate_title_header": true
        }),
    );
    let TableArchetype::MultipleVariables(mv) = &ds(&sm, "d").archetype else { panic!("expected MV") };
    assert_eq!(mv.variables[0].title, "Conc");
    assert_eq!(
        cell_num(&sm, "d", 0, 2, 0),
        Some(10.0),
        "F17(a): pasteTranspose propagate_title_header must propagate MV rename `Dose` -> `Conc` to calculated variable formula (source={:?})",
        mv.variables[2].source
    );

    // (b) table.paste mode=append_columns must pin unselected multiple_row_t_tests.
    let mut sr = table("column", &["A1", "A2", "B1", "B2"], 4, 1);
    fill(&mut sr, 4, 4, 1, |r, c, _| json!(value(r, c, 0)));
    ok_cmd(&mut sr, "stats.run", json!({ "sheet_id": "rt", "source_sheet_id": "d", "kind": "multiple_row_t_tests" }));
    let before_rt = result_facts(sr.document(), rs(&sr, "rt"));
    ok_cmd(&mut sr, "table.paste", json!({ "sheet_id": "d", "mode": "append_columns", "rows": [[900, 910], [905, 915], [910, 920], [915, 925]] }));
    assert_eq!(
        rs(&sr, "rt").analysis.selected_data_sets,
        vec![0, 1, 2, 3],
        "F17(b): table.paste append_columns must pin original 4 columns on unselected multiple_row_t_tests"
    );
    assert_eq!(difference(&before_rt, &result_facts(sr.document(), rs(&sr, "rt"))), None);
}

/// F18: `table.recodeLevels` must rewrite live-link `filter.row_match` (`ColumnEqualsFilter`),
/// update derived MV graph `x_level_order_override`, and keep pivoted-copy comparisons accurate
/// when merging levels.
#[test]
fn f18_recode_levels_rewrites_live_link_row_match_and_derived_mv_graph_overrides() {
    let mut s = table("multiple_variables", &["Dose", "Resp"], 6, 1);
    let rows = [("Ctrl", 10.0), ("Ctrl", 12.0), ("Low", 20.0), ("Low", 22.0), ("High", 30.0), ("High", 32.0)];
    let edits: Vec<Value> = rows
        .iter()
        .enumerate()
        .flat_map(|(r, &(d, y))| [json!({ "row": r, "col": 0, "value": d }), json!({ "row": r, "col": 1, "value": y })])
        .collect();
    ok_cmd(&mut s, "table.setCells", json!({ "sheet_id": "d", "edits": edits }));

    // (a) Live link with filter.row_match { column: 0, equals: "Ctrl", drop_column: false }.
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "linked", "kind": "multiple_variables", "cols": 2, "rows": 2 }));
    ok_cmd(
        &mut s,
        "table.pasteLink",
        json!({
            "target_sheet_id": "linked",
            "source_sheet_id": "d",
            "filter": { "row_match": { "column": 0, "equals": "Ctrl", "drop_column": false } }
        }),
    );
    assert_eq!(cell_num(&s, "linked", 0, 1, 0), Some(10.0));
    assert_eq!(cell_num(&s, "linked", 1, 1, 0), Some(12.0));

    // (b) Derived MV transform + MV graph with x_level_order_override containing "Ctrl".
    ok_cmd(
        &mut s,
        "transform.run",
        json!({ "sheet_id": "tx", "source_sheet_id": "d", "kind": "select_and_transform", "target_archetype": "MultipleVariables", "selected_data_sets": [0, 1] }),
    );
    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "g-mv", "data_sheet_id": "tx", "kind": "multivariate" }));
    {
        let mut doc = s.document().clone();
        let gs = doc.graph_sheet_mut(&SheetId::new("g-mv")).unwrap();
        gs.spec.multivariate = Some(MultivariateGraphEncoding {
            plot_mode: MultivariatePlotMode::BubbleScatter,
            x_column: 0,
            y_column: 1,
            color: ColorChannelMapping::Constant(curvebook_palette::Rgba8::BLACK),
            size: SizeChannelMapping::Constant { radius_pt: 3.0 },
            label_column: None,
            x_level_order_override: Some(LevelOrderSpec {
                order: LevelOrderKind::Explicit(vec![String::from("High"), String::from("Ctrl"), String::from("Low")]),
                reversed: false,
            }),
            show_convex_hulls: false,
            show_confidence_ellipses: false,
        });
        s = Session::from_document(doc);
    }

    // Recode "Ctrl" -> "Vehicle".
    ok_cmd(&mut s, "table.recodeLevels", json!({ "sheet_id": "d", "col": 0, "mappings": { "Ctrl": "Vehicle" } }));

    assert_eq!(
        cell_num(&s, "linked", 0, 1, 0),
        Some(10.0),
        "F18(a): recodeLevels must rewrite live-link filter.row_match so linked sheet keeps its 2 rows instead of emptying"
    );
    assert_eq!(cell_num(&s, "linked", 1, 1, 0), Some(12.0));

    let override_levels = match s
        .document()
        .graph_sheet(&SheetId::new("g-mv"))
        .unwrap()
        .spec
        .multivariate
        .as_ref()
        .unwrap()
        .x_level_order_override
        .as_ref()
        .map(|spec| &spec.order)
    {
        Some(LevelOrderKind::Explicit(levels)) => levels.clone(),
        other => panic!("expected Explicit override, got {other:?}"),
    };
    assert_eq!(
        override_levels,
        vec!["High", "Vehicle", "Low"],
        "F18(b): recodeLevels must rewrite x_level_order_override on derived MV transform graphs"
    );
}

/// F19 & F22: `table.setTitles` must propagate MV renames through intermediate column-preserving
/// transforms (`PruneRows`/`Math`/`Normalize`/`RemoveBaseline`/`RandomSample`); `table.fillSeries`
/// must propagate row-title renames to Volcano `pinned_labels` and refresh MV `VariableRole`.
#[test]
fn f19_set_titles_chained_transforms_and_fill_series_propagate_renames_and_roles() {
    // (a) MV -> PruneRows -> SelectAndTransform { filter_formula: "[Dose] > 0" }: rename Dose -> Conc.
    let mut sm = table("multiple_variables", &["Dose", "Y"], 6, 1);
    let mv_edits: Vec<Value> =
        (0..6).flat_map(|r| [json!({ "row": r, "col": 0, "value": (r as f64) }), json!({ "row": r, "col": 1, "value": 10.0 + r as f64 })]).collect();
    ok_cmd(&mut sm, "table.setCells", json!({ "sheet_id": "d", "edits": mv_edits }));
    ok_cmd(&mut sm, "transform.run", json!({ "sheet_id": "pruned", "source_sheet_id": "d", "kind": "prune_rows", "every_k_rows": 2 }));
    ok_cmd(
        &mut sm,
        "transform.run",
        json!({
            "sheet_id": "filtered",
            "source_sheet_id": "pruned",
            "kind": "select_and_transform",
            "target_archetype": "MultipleVariables",
            "filter_formula": "[Dose] > 0"
        }),
    );
    assert_eq!(rs(&sm, "filtered").status, ResultStatus::UpToDate);

    ok_cmd(&mut sm, "table.setTitles", json!({ "sheet_id": "d", "col": 0, "title": "Conc" }));
    assert_eq!(
        rs(&sm, "filtered").status,
        ResultStatus::UpToDate,
        "F19(a): table.setTitles must propagate MV rename through PruneRows to SelectAndTransform filter_formula, got {:?}",
        rs(&sm, "filtered").status
    );
    match &rs(&sm, "filtered").analysis.kind {
        AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform { filter_formula, .. }) => {
            assert_eq!(filter_formula.as_deref(), Some("[Conc] > 0"));
        }
        other => panic!("expected SelectAndTransform, got {other:?}"),
    }

    // (b) table.fillSeries (RowTitles) must propagate row-title renames to Volcano pinned_labels.
    let mut sv = worlds_groups::grouped_world().base;
    let gid = {
        let mut doc = sv.document().clone();
        let gs = doc.graph_sheets.first_mut().unwrap();
        let id = gs.id.clone();
        gs.spec.volcano.pinned_labels = vec![String::from("Topaz")];
        sv = Session::from_document(doc);
        id
    };
    ok_cmd(
        &mut sv,
        "table.fillSeries",
        json!({
            "sheet_id": "d",
            "target": { "kind": "row_titles" },
            "start_row": 0,
            "count": 4,
            "start_value": 1.0,
            "step": 1.0,
            "prefix": "Row "
        }),
    );
    assert_eq!(
        sv.document().graph_sheet(&gid).unwrap().spec.volcano.pinned_labels,
        vec!["Row 2"],
        "F19(b): table.fillSeries(RowTitles) must propagate rename `Topaz` -> `Row 2` to Volcano pinned_labels"
    );

    // (c) F22: table.fillSeries (DataColumn) replacing text with numbers refreshes inferred MV role.
    let mut sf = table("multiple_variables", &["Label", "Y"], 4, 1);
    let txt_edits: Vec<Value> = (0..4)
        .flat_map(|r| {
            let lbl = ["A", "B", "C", "D"][r];
            [json!({ "row": r, "col": 0, "value": lbl }), json!({ "row": r, "col": 1, "value": 10.0 + r as f64 })]
        })
        .collect();
    ok_cmd(&mut sf, "table.setCells", json!({ "sheet_id": "d", "edits": txt_edits }));
    let TableArchetype::MultipleVariables(mv_before) = &ds(&sf, "d").archetype else { panic!("expected MV") };
    assert_ne!(mv_before.variables[0].role, VariableRole::Continuous);

    ok_cmd(
        &mut sf,
        "table.fillSeries",
        json!({ "sheet_id": "d", "target": { "kind": "data_column", "col": 0 }, "start_row": 0, "count": 4, "start_value": 10.0, "step": 5.0 }),
    );
    let TableArchetype::MultipleVariables(mv_after) = &ds(&sf, "d").archetype else { panic!("expected MV") };
    assert_eq!(
        mv_after.variables[0].role,
        VariableRole::Continuous,
        "F22: table.fillSeries(DataColumn) writing numeric series into text MV column must refresh inferred role to Continuous"
    );
}

/// F21: `table.simulateXy` overwriting an existing `sheet_id` must guard outbound live links and
/// remap/invalidate dependent analyses (never silently running `VsControl: 2` against a shrunk
/// 1-column table).
#[test]
fn f21_simulate_xy_overwrite_guards_live_links_and_remaps_dependents() {
    let mut s = table("xy", &["Alfa", "Bravo", "Carla"], 6, 1);
    ok_cmd(&mut s, "table.setXCells", json!({ "sheet_id": "d", "start_row": 0, "values": [1, 2, 3, 4, 5, 6] }));
    fill(&mut s, 6, 3, 1, |r, c, _| json!(2.0 + (c + 1) as f64 * (r + 1) as f64 + value(r, c, 0) * 0.05));
    ok_cmd(
        &mut s,
        "fit.run",
        json!({
            "sheet_id": "fit",
            "source_sheet_id": "d",
            "kind": "straight_line",
            "selected_data_sets": [1, 2],
            "parameter_contrasts": {
                "family": { "VsControl": { "control_dataset_index": 2 } },
                "adjustment": "Holm",
                "prefer_profile_ci": false
            }
        }),
    );
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "linked", "kind": "xy", "cols": 3, "rows": 6 }));
    ok_cmd(&mut s, "table.pasteLink", json!({ "target_sheet_id": "linked", "source_sheet_id": "d" }));
    assert_eq!(rs(&s, "fit").status, ResultStatus::UpToDate);

    // Overwrite `d` with a 1-column simulated XY table (replicates: 1 -> 1 dataset column, col 1 & 2 gone).
    let out = ok_cmd(
        &mut s,
        "table.simulateXy",
        json!({
            "sheet_id": "d",
            "seed": 7,
            "row_count": 6,
            "replicates": 1,
            "x_min": 1.0,
            "x_max": 6.0,
            "equation_id": "straight_line",
            "parameters": { "Slope": 2.0, "YIntercept": 1.0 },
            "noise_kind": "none"
        }),
    );
    assert!(
        out.warnings.iter().any(|w| w.contains("detached") || w.contains("linked")),
        "F21: overwriting XY table with shrunk simulateXy must warn about detached outbound live link, got {:?}",
        out.warnings
    );
    assert!(
        matches!(rs(&s, "fit").status, ResultStatus::Failed { .. }),
        "F21: overwriting 3-col XY table with 1-col simulateXy must fail fit targeting deleted cols [1, 2], got {:?}",
        rs(&s, "fit").status
    );
    assert!(
        ds(&s, "linked").linked_regions.is_empty(),
        "F21: overwriting XY table with shrunk simulateXy must detach/guard stale outbound live link"
    );
}
