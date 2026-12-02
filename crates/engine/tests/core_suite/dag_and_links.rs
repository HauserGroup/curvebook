#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Reactive DAG recalculation, paste-link, external delimited links, info hooks, and result-tab extraction tests.

mod paste_link_predicates {
    use crate::common::{TempDir, col_sheet, ds, ok_cmd, rs, run_cmds, session_with};
    use curvebook_doc::{BaselineOperation, CellCoord, DataSheet, ProjectDocument};
    use curvebook_engine::Session;
    use serde_json::{Value, json};
    use std::fs;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn assert_row_state(sheet: &DataSheet, row: usize, expected_vals: &[f64], expected_excluded: bool) {
        for (col, &exp) in expected_vals.iter().enumerate() {
            let cell = sheet.cell(CellCoord::new(row, col, 0)).unwrap();
            assert_eq!(cell.excluded, expected_excluded, "row {row} col {col}");
            assert!((cell.value.finite_f64().unwrap() - exp).abs() < 1e-10, "row {row} col {col}: {cell:?}");
        }
    }

    fn assert_rows(sheet: &DataSheet, expected: &[(&[f64], bool)]) {
        for (r, (vals, excl)) in expected.iter().enumerate() {
            assert_row_state(sheet, r, vals, *excl);
        }
    }

    #[test]
    fn fa_x2_01_internal_paste_link_preserves_baseline_and_exclude_row_predicate_across_edit_recalc_and_roundtrip() -> TestResult {
        let mut s = session_with(
            "FA-X2-01 Internal Live Link",
            vec![
                col_sheet("src", "Source", &[("A", &[10.0, 10.0, 20.0, 5.0]), ("B", &[25.0, 35.0, 30.0, 22.0]), ("C", &[40.0, 50.0, 45.0, 30.0])]),
                col_sheet("dst", "Normalized Target", &[("A", &[0.0; 4]), ("B", &[0.0; 4]), ("C", &[0.0; 4])]),
            ],
        );
        run_cmds(
            &mut s,
            &[
                ("analysis.add", json!({ "source_sheet_id": "dst", "sheet_id": "res-desc", "kind": "descriptive" })),
                (
                    "table.pasteLink",
                    json!({ "target_sheet_id": "dst", "source_sheet_id": "src", "baseline": { "col": 0, "op": "difference" }, "exclude_row_predicate": "B > 20" }),
                ),
            ],
        );
        let dst0 = ds(&s, "dst");
        assert_eq!(
            (
                dst0.linked_regions.len(),
                dst0.linked_regions[0].spec.filter.baseline,
                dst0.linked_regions[0].spec.filter.exclude_row_predicate.as_deref()
            ),
            (1, Some((0, BaselineOperation::Difference)), Some("B > 20"))
        );
        assert_rows(dst0, &[(&[0.0, 15.0, 30.0], false), (&[0.0, 25.0, 40.0], true), (&[0.0, 10.0, 25.0], false), (&[0.0, 17.0, 25.0], false)]);
        assert!((rs(&s, "res-desc").lookup_scalar("Mean", Some(1)).unwrap() - 14.0).abs() < 1e-10);

        run_cmds(
            &mut s,
            &[
                ("table.setCell", json!({ "sheet_id": "src", "row": 1, "col": 0, "value": 20.0 })),
                ("table.setCell", json!({ "sheet_id": "src", "row": 2, "col": 1, "value": 50.0 })),
            ],
        );
        let expected_after: &[(&[f64], bool)] =
            &[(&[0.0, 15.0, 30.0], false), (&[0.0, 15.0, 30.0], false), (&[0.0, 30.0, 25.0], true), (&[0.0, 17.0, 25.0], false)];
        let expected_mean = (15.0 + 15.0 + 17.0) / 3.0;
        assert_rows(ds(&s, "dst"), expected_after);
        assert!((rs(&s, "res-desc").lookup_scalar("Mean", Some(1)).unwrap() - expected_mean).abs() < 1e-10);

        assert_eq!(ok_cmd(&mut s, "project.recalculate", json!({})).payload["refreshed_links"], json!(1));
        assert_rows(ds(&s, "dst"), expected_after);

        let mut reopened = Session::from_document(serde_json::from_str::<ProjectDocument>(&serde_json::to_string(s.document())?)?);
        assert_eq!(ok_cmd(&mut reopened, "project.recalculate", json!({})).payload["refreshed_links"], json!(1));
        assert_rows(ds(&reopened, "dst"), expected_after);
        assert!((rs(&reopened, "res-desc").lookup_scalar("Mean", Some(1)).unwrap() - expected_mean).abs() < 1e-10);
        Ok(())
    }

    #[test]
    fn fa_x2_01_external_csv_paste_link_preserves_percent_change_and_predicate_on_recalculate() -> TestResult {
        let dir = TempDir::try_new("csv-baseline-pred")?;
        let csv_path = dir.child("plate.csv");
        fs::write(&csv_path, "10,20\n10,30\n10,15\n")?;

        let mut s = session_with("FA-X2-01 External CSV", vec![col_sheet("dst", "CSV Target", &[("A", &[0.0; 3]), ("B", &[0.0; 3])])]);
        ok_cmd(
            &mut s,
            "table.pasteLink",
            json!({ "target_sheet_id": "dst", "source_path": csv_path.to_string_lossy(), "delimiter": ",", "baseline": { "col": 0, "op": "percent_change" }, "exclude_row_predicate": "B > 150" }),
        );
        assert_eq!(
            (ds(&s, "dst").linked_regions[0].spec.filter.baseline, ds(&s, "dst").linked_regions[0].spec.filter.exclude_row_predicate.as_deref()),
            (Some((0, BaselineOperation::PercentChange)), Some("B > 150"))
        );
        assert_rows(ds(&s, "dst"), &[(&[0.0, 100.0], false), (&[0.0, 200.0], true), (&[0.0, 50.0], false)]);

        fs::write(&csv_path, "10,20\n10,20\n10,40\n")?;
        assert_eq!(ok_cmd(&mut s, "project.recalculate", json!({})).payload["refreshed_links"], json!(1));
        assert_rows(ds(&s, "dst"), &[(&[0.0, 100.0], false), (&[0.0, 100.0], false), (&[0.0, 300.0], true)]);
        Ok(())
    }

    #[test]
    fn fa_x2_01_link_spec_precedence_and_legacy_project_deserialization_compat() -> TestResult {
        let mut s = session_with(
            "FA-X2-01 LinkSpec & Legacy",
            vec![
                col_sheet("src", "Source", &[("A", &[2.0, 4.0]), ("B", &[10.0, 12.0])]),
                col_sheet("dst-keep", "Keep", &[("A", &[0.0; 2]), ("B", &[0.0; 2])]),
                col_sheet("dst-override", "Override", &[("A", &[0.0; 2]), ("B", &[0.0; 2])]),
            ],
        );
        let base_link_spec = json!({
            "source": { "InternalSheet": { "sheet_id": "src", "kind": "DataSheet", "tab_id": null, "range": { "start": { "row": 0, "col": 0, "subcol": 0 }, "end": { "row": 1, "col": 1, "subcol": 0 } } } },
            "filter": { "row_window": null, "col_window": null, "decimate_every_k": null, "unstack_group_column": null, "parse_asterisk_exclusions": true, "baseline": [0, "Ratio"], "exclude_row_predicate": "B < 4" },
            "placement": { "mode": "Overwrite", "anchor": { "row": 0, "col": 0, "subcol": 0 }, "propagate_title_header": false, "skip_contiguous_blanks": false, "transpose": false }
        });
        run_cmds(
            &mut s,
            &[
                ("table.pasteLink", json!({ "target_sheet_id": "dst-keep", "link_spec": base_link_spec })),
                (
                    "table.pasteLink",
                    json!({ "target_sheet_id": "dst-override", "baseline": { "col": 0, "op": "difference" }, "exclude_row_predicate": "B > 8", "link_spec": base_link_spec }),
                ),
            ],
        );
        assert_rows(ds(&s, "dst-keep"), &[(&[1.0, 5.0], false), (&[1.0, 3.0], true)]);
        assert_eq!(
            (
                ds(&s, "dst-override").linked_regions[0].spec.filter.baseline,
                ds(&s, "dst-override").linked_regions[0].spec.filter.exclude_row_predicate.as_deref()
            ),
            (Some((0, BaselineOperation::Difference)), Some("B > 8"))
        );
        assert_rows(ds(&s, "dst-override"), &[(&[0.0, 8.0], false), (&[0.0, 8.0], false)]);

        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "src", "row": 1, "col": 1, "value": 14.0 }));
        assert_rows(ds(&s, "dst-keep"), &[(&[1.0, 5.0], false), (&[1.0, 3.5], true)]);
        assert_rows(ds(&s, "dst-override"), &[(&[0.0, 8.0], false), (&[0.0, 10.0], true)]);

        let mut doc_json: Value = serde_json::to_value(s.document())?;
        for sheet in doc_json["data_sheets"].as_array_mut().unwrap() {
            for reg in sheet["linked_regions"].as_array_mut().unwrap() {
                if let Some(m) = reg["spec"]["filter"].as_object_mut() {
                    m.remove("baseline");
                    m.remove("exclude_row_predicate");
                }
            }
        }
        let mut legacy = Session::from_document(serde_json::from_value::<ProjectDocument>(doc_json)?);
        assert_eq!(
            (
                ds(&legacy, "dst-keep").linked_regions[0].spec.filter.baseline,
                ds(&legacy, "dst-keep").linked_regions[0].spec.filter.exclude_row_predicate.as_deref()
            ),
            (None, None)
        );
        ok_cmd(&mut legacy, "project.recalculate", json!({}));
        assert_rows(ds(&legacy, "dst-keep"), &[(&[2.0, 10.0], false), (&[4.0, 14.0], false)]);
        Ok(())
    }
}

mod append_and_external_links {
    use crate::common::{TempDir, assert_err_code, col_sheet, ds, grouped_rep_sheet, ok_cmd, rs, run_cmds, session_with, xy_sheet};
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, CellCoord, ConstantValue, ErrorCode, FitMethod, GroupedTable, HookSource, InfoSheet, NonlinearFitSpec,
        NormalizeAnchor, ParameterRule, ParameterScope, ProjectDocument, ResultSheet, ResultStatus, SheetCellRange, SheetId, SubcolumnMode,
        TableArchetype, TransformAnalysisSpec, WeightingScheme,
    };
    use curvebook_engine::{Session, dag};
    use serde_json::json;
    use std::fs;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn import_csv(s: &mut Session, id: &str, csv: &str) {
        ok_cmd(s, "table.importCsv", json!({ "sheet_id": id, "csv": csv, "has_header": false, "archetype": "column" }));
    }

    fn col_opt_nums(s: &Session, id: &str, col: usize) -> Vec<Option<f64>> {
        subcol_opt_nums(s, id, col, 0)
    }

    fn subcol_opt_nums(s: &Session, id: &str, col: usize, sub: usize) -> Vec<Option<f64>> {
        let sheet = ds(s, id);
        (0..sheet.archetype.row_count()).map(|r| sheet.cell(CellCoord::new(r, col, sub)).and_then(|c| c.active_number())).collect()
    }

    #[test]
    fn r1_s07_01_append_rows_link_preserves_user_rows_on_create_refresh_grow_and_shrink() -> TestResult {
        let mut s = Session::new();
        import_csv(&mut s, "dst", "1\n2\n3\n4\n5");
        import_csv(&mut s, "src", "100\n200\n300");
        ok_cmd(&mut s, "table.pasteLink", json!({ "target_sheet_id": "dst", "source_sheet_id": "src", "mode": "append" }));

        let exp_range = SheetCellRange::new(CellCoord::new(5, 0, 0), CellCoord::new(7, 0, 0));
        assert_eq!(col_opt_nums(&s, "dst", 0), vec![Some(1.0), Some(2.0), Some(3.0), Some(4.0), Some(5.0), Some(100.0), Some(200.0), Some(300.0)]);
        assert_eq!((ds(&s, "dst").linked_regions.len(), ds(&s, "dst").linked_regions[0].target_range), (1, exp_range));

        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "src", "row": 1, "col": 0, "value": 250.0 }));
        assert_eq!(col_opt_nums(&s, "dst", 0), vec![Some(1.0), Some(2.0), Some(3.0), Some(4.0), Some(5.0), Some(100.0), Some(250.0), Some(300.0)]);

        ok_cmd(&mut s, "table.clearCells", json!({ "sheet_id": "src", "cells": [{ "row": 2, "col": 0 }] }));
        assert_eq!(col_opt_nums(&s, "dst", 0), vec![Some(1.0), Some(2.0), Some(3.0), Some(4.0), Some(5.0), Some(100.0), Some(250.0), None]);
        assert_eq!(ds(&s, "dst").linked_regions[0].target_range, exp_range);

        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "src", "row": 2, "col": 0, "value": 350.0 }));
        assert_eq!(col_opt_nums(&s, "dst", 0), vec![Some(1.0), Some(2.0), Some(3.0), Some(4.0), Some(5.0), Some(100.0), Some(250.0), Some(350.0)]);
        assert_eq!(ds(&s, "dst").linked_regions[0].target_range, exp_range);
        Ok(())
    }

    #[test]
    fn r1_s07_01b_append_columns_and_grouped_subcol_shrink_refresh_in_place() -> TestResult {
        let mut s = session_with(
            "AppendColumns",
            vec![
                col_sheet("dst-col", "Target", &[("Baseline", &[10.0, 20.0])]),
                col_sheet("src-col", "Source", &[("TreatA", &[1.0, 2.0]), ("TreatB", &[3.0, 4.0])]),
            ],
        );
        ok_cmd(
            &mut s,
            "table.pasteLink",
            json!({ "target_sheet_id": "dst-col", "source_sheet_id": "src-col", "mode": "append_columns", "propagate_title_header": true }),
        );
        assert_eq!(
            (col_opt_nums(&s, "dst-col", 0), col_opt_nums(&s, "dst-col", 1), col_opt_nums(&s, "dst-col", 2)),
            (vec![Some(10.0), Some(20.0)], vec![Some(1.0), Some(2.0)], vec![Some(3.0), Some(4.0)])
        );
        let titles = |sess: &Session| match &ds(sess, "dst-col").archetype {
            TableArchetype::Column(t) => t.data_sets.iter().map(|d| d.title.clone()).collect::<Vec<_>>(),
            _ => panic!("expected Column"),
        };
        assert_eq!(titles(&s), vec!["Baseline", "TreatA", "TreatB"]);

        run_cmds(
            &mut s,
            &[
                ("table.setCell", json!({ "sheet_id": "src-col", "row": 0, "col": 0, "value": 11.0 })),
                ("table.setGroupTitles", json!({ "sheet_id": "src-col", "col": 0, "title": "TreatA_v2" })),
            ],
        );
        assert_eq!(
            (col_opt_nums(&s, "dst-col", 0), col_opt_nums(&s, "dst-col", 1), ds(&s, "dst-col").linked_regions.len()),
            (vec![Some(10.0), Some(20.0)], vec![Some(11.0), Some(2.0)], 1)
        );
        assert_eq!(titles(&s), vec!["Baseline", "TreatA_v2", "TreatB"]);

        let g_src = grouped_rep_sheet(
            "g-src",
            "G Source",
            &["R0", "R1"],
            &[("A", &[&[1.0, 2.0, 3.0], &[11.0, 12.0, 13.0]]), ("B", &[&[4.0, 5.0, 6.0], &[14.0, 15.0, 16.0]])],
        );
        let g_dst =
            curvebook_doc::DataSheet::new("g-dst", "G Dest", TableArchetype::Grouped(GroupedTable::new(SubcolumnMode::RawReplicates(3), 2, 2)?))?;
        let mut gs = session_with("Grouped Shrink", vec![g_src, g_dst]);
        ok_cmd(
            &mut gs,
            "table.pasteLink",
            json!({ "target_sheet_id": "g-dst", "source_sheet_id": "g-src", "mode": "overwrite", "start_row": 0, "start_col": 0 }),
        );
        assert_eq!(subcol_opt_nums(&gs, "g-dst", 1, 2)[1], Some(16.0));

        let clear_cells: Vec<_> =
            [(1, 0), (0, 1), (1, 1)].into_iter().flat_map(|(r, c)| (0..3).map(move |sc| json!({ "row": r, "col": c, "subcol": sc }))).collect();
        ok_cmd(&mut gs, "table.clearCells", json!({ "sheet_id": "g-src", "cells": clear_cells }));
        assert_eq!(
            (
                subcol_opt_nums(&gs, "g-dst", 0, 0),
                subcol_opt_nums(&gs, "g-dst", 0, 2),
                subcol_opt_nums(&gs, "g-dst", 1, 0),
                subcol_opt_nums(&gs, "g-dst", 1, 2)
            ),
            (vec![Some(1.0), None], vec![Some(3.0), None], vec![None, None], vec![None, None])
        );
        Ok(())
    }

    #[test]
    fn r1_s07_03_external_delimited_link_clears_stale_rows_on_shrink_and_append() -> TestResult {
        let dir = TempDir::try_new("external-refresh")?;
        let (plate_path, append_path) = (dir.child("plate.csv"), dir.child("plate_append.csv"));
        fs::write(&plate_path, "1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n")?;

        let mut s = Session::new();
        import_csv(&mut s, "d", "0");
        ok_cmd(&mut s, "table.pasteLink", json!({ "target_sheet_id": "d", "source_path": plate_path.to_string_lossy(), "delimiter": "," }));
        assert_eq!(col_opt_nums(&s, "d", 0), (1..=10).map(|v| Some(f64::from(v))).collect::<Vec<_>>());

        fs::write(&plate_path, "11\n12\n13\n14\n15\n16\n17\n18\n")?;
        assert_eq!(ok_cmd(&mut s, "project.recalculate", json!({})).payload["refreshed_links"], json!(1));
        let expected_8: Vec<_> = (11..=18).map(|v| Some(f64::from(v))).collect();
        let after = col_opt_nums(&s, "d", 0);
        assert_eq!((&after[0..8], &after[8..10]), (expected_8.as_slice(), [None, None].as_slice()));
        assert_eq!(
            (ds(&s, "d").linked_regions.len(), ds(&s, "d").linked_regions[0].target_range),
            (1, SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(7, 0, 0)))
        );

        fs::remove_file(&plate_path)?;
        assert!(s.execute("project.recalculate", json!({})).is_err());
        assert_eq!(&col_opt_nums(&s, "d", 0)[0..8], expected_8.as_slice());

        fs::write(&append_path, "100\n200\n300\n")?;
        let mut s_app = Session::new();
        import_csv(&mut s_app, "app", "1\n2");
        ok_cmd(
            &mut s_app,
            "table.importCsv",
            json!({ "sheet_id": "app", "path": append_path.to_string_lossy(), "has_header": false, "mode": "append", "link": true }),
        );
        assert_eq!(col_opt_nums(&s_app, "app", 0), vec![Some(1.0), Some(2.0), Some(100.0), Some(200.0), Some(300.0)]);

        fs::write(&append_path, "105\n205\n305\n405\n")?;
        ok_cmd(&mut s_app, "project.recalculate", json!({}));
        assert_eq!(col_opt_nums(&s_app, "app", 0), vec![Some(1.0), Some(2.0), Some(105.0), Some(205.0), Some(305.0), Some(405.0)]);

        fs::write(&append_path, "110\n220\n")?;
        ok_cmd(&mut s_app, "project.recalculate", json!({}));
        assert_eq!(col_opt_nums(&s_app, "app", 0), vec![Some(1.0), Some(2.0), Some(110.0), Some(220.0), None, None]);
        assert_eq!(
            (ds(&s_app, "app").linked_regions.len(), ds(&s_app, "app").linked_regions[0].target_range),
            (1, SheetCellRange::new(CellCoord::new(2, 0, 0), CellCoord::new(3, 0, 0)))
        );
        Ok(())
    }

    #[test]
    fn r1_s07_08a_calculated_variables_never_fall_back_to_unrelated_info_sheet() -> TestResult {
        let mut s = Session::new();
        run_cmds(
            &mut s,
            &[
                ("sheet.createData", json!({ "sheet_id": "plate2", "info_sheet_id": "plate2-info", "auto_info": true })),
                ("info.setConstant", json!({ "sheet_id": "plate2-info", "name": "K", "value": 10.0 })),
                (
                    "sheet.createData",
                    json!({ "sheet_id": "mv", "kind": "multiple_variables", "cols": 2, "rows": 3, "info_sheet_id": "mv-info", "auto_info": true }),
                ),
                ("table.setGroupTitles", json!({ "sheet_id": "mv", "col": 0, "title": "Raw" })),
                ("info.setConstant", json!({ "sheet_id": "mv-info", "name": "K", "value": 3.0 })),
                ("table.setCalculatedVariable", json!({ "sheet_id": "mv", "title": "C", "formula": "=[Raw] * Info(\"K\")" })),
                ("table.setCell", json!({ "sheet_id": "mv", "row": 0, "col": 0, "value": 1.0 })),
            ],
        );
        assert_eq!(col_opt_nums(&s, "mv", 2)[0], Some(3.0));

        assert_err_code(&mut s, "sheet.delete", json!({ "sheet_id": "mv-info", "cascade": false }), ErrorCode::Conflict);
        let err_del = s.execute("sheet.delete", json!({ "sheet_id": "mv-info" })).unwrap_err();
        assert!(
            err_del.message().contains("failed")
                && s.document().info_sheet(&SheetId::new("mv-info")).is_some()
                && col_opt_nums(&s, "mv", 2)[0] == Some(3.0)
        );

        let mut broken_doc = s.document().clone();
        broken_doc.data_sheet_mut(&SheetId::new("mv")).unwrap().info_sheet_id = None;
        assert!(dag::recalculate_project(&mut broken_doc).unwrap_err().message().contains("failed"));

        let mut s_plain = Session::new();
        run_cmds(
            &mut s_plain,
            &[
                ("sheet.createData", json!({ "sheet_id": "other", "info_sheet_id": "other-info", "auto_info": true })),
                ("info.setConstant", json!({ "sheet_id": "other-info", "name": "K", "value": 99.0 })),
                (
                    "sheet.createData",
                    json!({ "sheet_id": "mv-no-info", "kind": "multiple_variables", "cols": 1, "rows": 2, "info_sheet_id": "mv-plain-info", "auto_info": true }),
                ),
                ("table.setGroupTitles", json!({ "sheet_id": "mv-no-info", "col": 0, "title": "Raw" })),
                ("table.setCalculatedVariable", json!({ "sheet_id": "mv-no-info", "title": "Dbl", "formula": "=[Raw] * 2" })),
                ("table.setCell", json!({ "sheet_id": "mv-no-info", "row": 0, "col": 0, "value": 4.0 })),
                ("sheet.delete", json!({ "sheet_id": "mv-plain-info" })),
            ],
        );
        assert!(
            s_plain.document().info_sheet(&SheetId::new("mv-plain-info")).is_none()
                && ds(&s_plain, "mv-no-info").info_sheet_id.is_none()
                && col_opt_nums(&s_plain, "mv-no-info", 1)[0] == Some(8.0)
        );
        Ok(())
    }

    #[test]
    fn r1_s07_08b_fit_and_transform_hooks_strictly_require_bound_info_sheet() -> TestResult {
        let mut doc = ProjectDocument::new("Hook Binding Regression")?;
        for (id, val) in [("plate2-info", 1000.0), ("curve-info", 50.0)] {
            let mut info = InfoSheet::new_preseeded(id, id)?;
            info.set_constant("Scale", ConstantValue::Number(val), None)?;
            info.set_constant("Top", ConstantValue::Number(val), None)?;
            doc.add_info_sheet(info)?;
        }
        let (doses, resp) = ([-9.0, -8.0, -7.0, -6.0, -5.0, -4.0], [2.0, 5.0, 15.0, 35.0, 46.0, 49.0]);
        let mut d1 = xy_sheet("xy-1", "Dose Response", "X", &doses, &[("Y", &resp)]);
        d1.info_sheet_id = Some(SheetId::new("curve-info"));
        doc.add_data_sheet(d1)?;
        doc.add_data_sheet(xy_sheet("xy-2", "Dose Response 2", "X", &doses, &[("Y", &resp)]))?;

        doc.add_result_sheet(ResultSheet::new(AnalysisSpec::new(
            "res-xform",
            "xy-1",
            AnalysisKind::Transform(TransformAnalysisSpec::Normalize {
                zero_anchor: NormalizeAnchor::FixedValue(0.0),
                hundred_anchor: NormalizeAnchor::Hooked(HookSource::InfoConstant { info_sheet_id: None, constant_name: String::from("Scale") }),
                output_percent: true,
                per_data_set: false,
            }),
        )?)?)?;

        let mk_nl = |info_id: Option<&str>| {
            let mut nl = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
            nl.method = FitMethod::LeastSquares;
            nl.weighting = WeightingScheme::None;
            nl.parameter_rules.push(ParameterRule {
                name: String::from("Top"),
                scope: ParameterScope::HookedConstant(HookSource::InfoConstant {
                    info_sheet_id: info_id.map(SheetId::new),
                    constant_name: String::from("Top"),
                }),
                initial_override: None,
                lower_bound: None,
                upper_bound: None,
            });
            nl
        };
        doc.add_result_sheet(ResultSheet::new(AnalysisSpec::new("res-fit", "xy-1", AnalysisKind::NonlinearRegression(mk_nl(None)))?)?)?;
        doc.add_result_sheet(ResultSheet::new(AnalysisSpec::new("res-chain", "res-xform", AnalysisKind::NonlinearRegression(mk_nl(None)))?)?)?;
        doc.add_result_sheet(ResultSheet::new(AnalysisSpec::new(
            "res-explicit",
            "xy-2",
            AnalysisKind::NonlinearRegression(mk_nl(Some("curve-info"))),
        )?)?)?;

        dag::recalculate_project(&mut doc)?;
        let rids = ["res-xform", "res-fit", "res-chain", "res-explicit"];
        let mut s = Session::from_document(doc);
        for rid in rids {
            assert_eq!(rs(&s, rid).status, ResultStatus::UpToDate);
        }

        assert_err_code(&mut s, "sheet.delete", json!({ "sheet_id": "curve-info", "cascade": false }), ErrorCode::Conflict);
        ok_cmd(&mut s, "sheet.delete", json!({ "sheet_id": "curve-info" }));
        assert!(s.document().info_sheet(&SheetId::new("curve-info")).is_none() && ds(&s, "xy-1").info_sheet_id.is_none());
        for rid in rids {
            assert!(matches!(rs(&s, rid).status, ResultStatus::Failed { .. }) && rs(&s, rid).fitted_curves.is_empty());
        }
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "xy-1", "row": 0, "col": 0, "value": 2.5 }));
        for rid in rids {
            assert!(matches!(rs(&s, rid).status, ResultStatus::Failed { .. }));
        }
        Ok(())
    }
}

mod external_link_and_region_guards {

    use crate::common::{TempDir, assert_err_cases, cell_num, ds, ok_cmd, run_cmds, save_and_reopen};
    use curvebook_engine::{ErrorCode, Session};
    use serde_json::json;

    #[test]
    fn r1_s07_03_external_csv_and_tsv_shrink_grow_and_empty_refresh() -> Result<(), String> {
        let dir = TempDir::try_new("s4a-eng")?;
        let (csv_path, tsv_path, offset_csv, save_path) =
            (dir.child("external.csv"), dir.child("external.tsv"), dir.child("offset.csv"), dir.child("project.curvebook"));
        std::fs::write(&csv_path, "1,10,100\n2,20,200\n3,30,300\n4,40,400\n").map_err(|e| e.to_string())?;
        std::fs::write(&tsv_path, "10\t1.5\t2.5\t3.5\n20\t4.5\t5.5\t6.5\n30\t7.5\t8.5\t9.5\n").map_err(|e| e.to_string())?;
        std::fs::write(&offset_csv, "1.25,2.5\n3.75,4.5\n").map_err(|e| e.to_string())?;

        let mut session = Session::new();
        run_cmds(
            &mut session,
            &[
                ("sheet.createData", json!({ "sheet_id": "d-csv", "kind": "column", "cols": 3, "rows": 4 })),
                ("sheet.createData", json!({ "sheet_id": "d-tsv", "kind": "column", "cols": 4, "rows": 3 })),
                ("table.pasteLink", json!({ "target_sheet_id": "d-csv", "source_path": csv_path.to_string_lossy(), "delimiter": "," })),
                ("table.pasteLink", json!({ "target_sheet_id": "d-tsv", "source_path": tsv_path.to_string_lossy(), "delimiter": "\t" })),
            ],
        );
        assert_eq!(
            (cell_num(&session, "d-csv", 3, 0, 0), cell_num(&session, "d-csv", 3, 2, 0), cell_num(&session, "d-tsv", 2, 3, 0)),
            (Some(4.0), Some(400.0), Some(9.5))
        );

        std::fs::write(&csv_path, "1,11,111\n2,22,222\n").map_err(|e| e.to_string())?;
        std::fs::write(&tsv_path, "99\t8.25\n").map_err(|e| e.to_string())?;
        ok_cmd(&mut session, "project.recalculate", json!({ "include_external_links": true }));
        assert_eq!(
            (
                cell_num(&session, "d-csv", 0, 1, 0),
                cell_num(&session, "d-csv", 1, 2, 0),
                cell_num(&session, "d-csv", 2, 0, 0),
                cell_num(&session, "d-csv", 3, 2, 0)
            ),
            (Some(11.0), Some(222.0), None, None)
        );
        assert_eq!(
            (
                cell_num(&session, "d-tsv", 0, 0, 0),
                cell_num(&session, "d-tsv", 0, 1, 0),
                cell_num(&session, "d-tsv", 0, 2, 0),
                cell_num(&session, "d-tsv", 0, 3, 0),
                cell_num(&session, "d-tsv", 2, 3, 0)
            ),
            (Some(99.0), Some(8.25), None, None, None)
        );

        // Shrink to empty (0 rows) then grow back.
        std::fs::write(&csv_path, "").map_err(|e| e.to_string())?;
        ok_cmd(&mut session, "project.recalculate", json!({ "include_external_links": true }));
        assert_eq!((cell_num(&session, "d-csv", 0, 0, 0), cell_num(&session, "d-csv", 1, 2, 0)), (None, None));
        std::fs::write(&csv_path, "5,55,555\n6,66,666\n7,77,777\n").map_err(|e| e.to_string())?;
        ok_cmd(&mut session, "project.recalculate", json!({ "include_external_links": true }));
        assert_eq!(cell_num(&session, "d-csv", 2, 2, 0), Some(777.0));

        // Offset placement via importCsv { link: true, replace: false }.
        run_cmds(
            &mut session,
            &[
                ("sheet.createData", json!({ "sheet_id": "d-offset", "kind": "column", "cols": 4, "rows": 5 })),
                (
                    "table.importCsv",
                    json!({ "sheet_id": "d-offset", "path": offset_csv.to_string_lossy(), "delimiter": ",", "replace": false, "link": true, "has_header": false, "start_row": 1, "start_col": 1 }),
                ),
            ],
        );
        assert_eq!((cell_num(&session, "d-offset", 1, 1, 0), cell_num(&session, "d-offset", 2, 2, 0)), (Some(1.25), Some(4.5)));
        std::fs::write(&offset_csv, "9.5,8.5\n").map_err(|e| e.to_string())?;
        ok_cmd(&mut session, "project.recalculate", json!({ "include_external_links": true }));
        assert_eq!((cell_num(&session, "d-offset", 1, 1, 0), cell_num(&session, "d-offset", 2, 2, 0)), (Some(9.5), None));
        assert_eq!(save_and_reopen(&mut session, &save_path).document().data_sheets.len(), 3);
        Ok(())
    }

    #[test]
    fn r1_s07_07_linked_region_rejects_edits_exclusions_clears_pastes_and_recodes() -> Result<(), String> {
        let dir = TempDir::try_new("s4a-eng")?;
        let csv_path = dir.child("mv.csv");
        std::fs::write(&csv_path, "A,10\nB,20\n").map_err(|e| e.to_string())?;

        let mut session = Session::new();
        run_cmds(
            &mut session,
            &[
                ("sheet.createData", json!({ "sheet_id": "src", "kind": "xy", "cols": 1, "rows": 3 })),
                ("table.setXCells", json!({ "sheet_id": "src", "values": [1.0, 2.0, 3.0] })),
                ("table.setCells", json!({ "sheet_id": "src", "rows": [[10.0], [20.0], [30.0]] })),
                ("sheet.createData", json!({ "sheet_id": "dst", "kind": "xy", "cols": 2, "replicates": 2, "rows": 4 })),
                (
                    "table.pasteLink",
                    json!({ "target_sheet_id": "dst", "source_sheet_id": "src", "source_range": { "start": { "row": 0, "col": 0, "subcol": 0 }, "end": { "row": 2, "col": 0, "subcol": 0 } }, "start_row": 0, "start_col": 0, "start_subcol": 0 }),
                ),
                ("sheet.createData", json!({ "sheet_id": "mv-linked", "kind": "multiple_variables", "cols": 2, "rows": 2 })),
                (
                    "table.importCsv",
                    json!({ "sheet_id": "mv-linked", "path": csv_path.to_string_lossy(), "delimiter": ",", "replace": false, "has_header": false, "link": true }),
                ),
            ],
        );

        assert_err_cases(
            &mut session,
            &[
                ("table.setCell", json!({ "sheet_id": "dst", "row": 1, "col": 0, "subcol": 0, "value": 999.0 }), ErrorCode::Conflict),
                (
                    "table.setCells",
                    json!({ "sheet_id": "dst", "edits": [{ "row": 0, "col": 0, "subcol": 1, "value": 77.0 }, { "row": 2, "col": 0, "subcol": 0, "value": 888.0 }] }),
                    ErrorCode::Conflict,
                ),
                ("table.excludeCells", json!({ "sheet_id": "dst", "row": 0, "col": 0, "subcol": 0, "excluded": true }), ErrorCode::Conflict),
                (
                    "table.excludeCells",
                    json!({ "sheet_id": "dst", "cells": [{ "row": 0, "col": 0, "subcol": 1 }, { "row": 1, "col": 0, "subcol": 0 }], "excluded": true }),
                    ErrorCode::Conflict,
                ),
                (
                    "table.excludeCells",
                    json!({ "sheet_id": "dst", "row_start": 0, "row_end": 1, "col_start": 0, "col_end": 0, "subcol_start": 0, "subcol_end": 1, "excluded": true }),
                    ErrorCode::Conflict,
                ),
                (
                    "table.excludeCellsWithReason",
                    json!({ "sheet_id": "dst", "row": 1, "col": 0, "subcol": 0, "reason_tag": "outlier" }),
                    ErrorCode::Conflict,
                ),
                ("table.clearCells", json!({ "sheet_id": "dst", "row": 1, "col": 0, "subcol": 0 }), ErrorCode::Conflict),
                ("table.clearCells", json!({ "sheet_id": "dst", "cells": [{ "row": 1, "col": 0, "subcol": 0 }] }), ErrorCode::Conflict),
                (
                    "table.clearCells",
                    json!({ "sheet_id": "dst", "row_start": 1, "row_end": 2, "col_start": 0, "col_end": 0, "subcol_start": 0, "subcol_end": 0 }),
                    ErrorCode::Conflict,
                ),
                ("table.clearCells", json!({ "sheet_id": "dst", "all": true }), ErrorCode::Conflict),
                (
                    "table.paste",
                    json!({ "sheet_id": "dst", "text": "55\n66\n", "start_row": 1, "start_col": 0, "start_subcol": 0, "mode": "overwrite" }),
                    ErrorCode::Conflict,
                ),
                (
                    "table.paste",
                    json!({ "sheet_id": "dst", "text": "99\n", "start_row": 0, "start_col": 0, "start_subcol": 0, "mode": "insert_rows" }),
                    ErrorCode::Conflict,
                ),
                (
                    "table.importCsv",
                    json!({ "sheet_id": "dst", "csv": "91\n92\n", "has_header": false, "replace": false, "link": false, "start_row": 0, "start_col": 0, "start_subcol": 0 }),
                    ErrorCode::Conflict,
                ),
                ("table.recodeLevels", json!({ "sheet_id": "mv-linked", "col": 0, "mappings": { "A": "Alpha" } }), ErrorCode::Conflict),
            ],
        );
        assert_eq!((cell_num(&session, "dst", 0, 0, 1), cell_num(&session, "dst", 2, 0, 0)), (None, Some(30.0)));

        // Adjacent unlinked edits succeed, round-trip preserves link, and unlink+clear detaches it cleanly.
        run_cmds(
            &mut session,
            &[
                ("table.setCell", json!({ "sheet_id": "dst", "row": 0, "col": 0, "subcol": 1, "value": 42.0 })),
                ("table.excludeCells", json!({ "sheet_id": "dst", "row": 0, "col": 0, "subcol": 1, "excluded": true })),
                ("table.setCell", json!({ "sheet_id": "dst", "row": 3, "col": 0, "subcol": 0, "value": 99.0 })),
                ("table.setCell", json!({ "sheet_id": "dst", "row": 0, "col": 1, "subcol": 0, "value": 5.0 })),
                ("table.setXCells", json!({ "sheet_id": "dst", "row": 0, "value": 1.0 })),
                ("table.excludeCells", json!({ "sheet_id": "dst", "target": "x", "row": 0, "excluded": true })),
            ],
        );
        let reloaded = save_and_reopen(&mut session, &dir.child("linked.curvebook"));
        assert_eq!((ds(&reloaded, "dst").linked_regions.len(), cell_num(&reloaded, "dst", 1, 0, 0)), (1, Some(20.0)));

        run_cmds(
            &mut session,
            &[
                ("table.clearCells", json!({ "sheet_id": "dst", "all": true, "unlink": true })),
                ("table.setCell", json!({ "sheet_id": "dst", "row": 1, "col": 0, "subcol": 0, "value": 123.0 })),
            ],
        );
        assert!(ds(&session, "dst").linked_regions.is_empty() && cell_num(&session, "dst", 1, 0, 0) == Some(123.0));
        Ok(())
    }
}

mod failed_recompute_and_dirty_hooks {
    use crate::common::{ok_cmd, rs, session_with, xy_sheet};
    use curvebook_chart::compile_graph;
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, CellCoord, ChecklistItem, ChecklistStatus, ConstantValue, CurveSamplePoint, EmbeddedTableStyle, ErrorCode,
        FittedCurveOverlay, FloatingNote, GraphAnnotation, GraphSheet, HookSource, ImportFilterSpec, ImportLinkSpec, ImportPlacementSpec, InfoSheet,
        InternalLinkKind, LinkSource, LinkedDataRegion, NonlinearFitSpec, NormalizeAnchor, PairwiseComparisonRecord, ProjectDocument, RectPt,
        RegressionOverlaySpec, ResultCell, ResultScalarEntry, ResultSheet, ResultStatus, ResultTab, ResultTabKind, SheetCellRange, SheetId,
        TableArchetype, TransformAnalysisSpec,
    };
    use curvebook_engine::Session;
    use curvebook_engine::dag::recalculate_project_with_report;
    use curvebook_fit::HookContext;
    use curvebook_testkit::metrics::assert_approx_eq;
    use curvebook_transform::TransformContext;
    use serde_json::json;
    use std::collections::HashSet;

    #[test]
    fn r1_x2_01_failed_recompute_clears_stale_outputs_and_consumers_reject_failed() {
        let mut s = session_with("x2-01", vec![xy_sheet("d", "d", "X", &[1.0, 2.0, 3.0, 4.0, 5.0], &[("Y", &[2.0, 4.1, 5.9, 8.2, 9.9])])]);
        ok_cmd(&mut s, "analysis.add", json!({"source_sheet_id": "d", "sheet_id": "lin", "kind": "linear"}));

        let norm_spec = AnalysisSpec::new(
            "tr",
            "d",
            AnalysisKind::Transform(TransformAnalysisSpec::Normalize {
                zero_anchor: NormalizeAnchor::FixedValue(0.0),
                hundred_anchor: NormalizeAnchor::Hooked(HookSource::ResultScalar {
                    result_sheet_id: SheetId::new("lin"),
                    parameter_key: String::from("Slope"),
                    data_set_index: None,
                }),
                output_percent: true,
                per_data_set: true,
            }),
        )
        .unwrap();
        let nl_spec = AnalysisSpec::new("nl", "tr", AnalysisKind::NonlinearRegression(NonlinearFitSpec::new("straight_line"))).unwrap();

        let mut doc2 = s.document().clone();
        doc2.add_result_sheet(ResultSheet::new(norm_spec).unwrap()).unwrap();
        doc2.add_result_sheet(ResultSheet::new(nl_spec).unwrap()).unwrap();
        assert!(recalculate_project_with_report(&mut doc2).unwrap().failed_result_sheets.is_empty());

        {
            let lin = doc2.result_sheets.iter_mut().find(|r| r.id.as_str() == "lin").unwrap();
            assert!(
                lin.status == ResultStatus::UpToDate
                    && lin.lookup_scalar("Slope", None).is_some()
                    && !lin.tabs.is_empty()
                    && !lin.fitted_curves.is_empty()
            );
            lin.pairwise_comparisons.push(PairwiseComparisonRecord {
                group_a: 0,
                group_b: 1,
                label_a: "A".into(),
                label_b: "B".into(),
                estimate_diff: Some(1.0),
                raw_p_or_q: 0.01,
                is_fdr_q: false,
                significant: true,
            });
            lin.checklist.push(ChecklistItem {
                assumption: "Stale item".into(),
                status: ChecklistStatus::Pass,
                diagnostic_metric: None,
                explanation: "Stale detail".into(),
                remediation: None,
            });
            lin.floating_notes.push(FloatingNote::new("n1", RectPt::new(0.0, 0.0, 50.0, 20.0), "stale note"));
        }

        let mut s2 = Session::from_document(doc2);
        for r in 0..3 {
            let _ = s2.execute("table.excludeCells", json!({"sheet_id": "d", "row": r, "col": 0, "subcol": 0}));
        }

        for failed_id in ["lin", "tr", "nl"] {
            let res = rs(&s2, failed_id);
            assert!(matches!(res.status, ResultStatus::Failed { .. }) && res.lookup_scalar("Slope", None).is_none());
            assert!(
                res.scalars.is_empty()
                    && res.tabs.is_empty()
                    && res.fitted_curves.is_empty()
                    && res.pairwise_comparisons.is_empty()
                    && res.analyzable_data.is_none()
                    && res.checklist.is_empty()
            );
            assert_eq!(res.floating_notes.len(), usize::from(failed_id == "lin"));
        }

        // Defense-in-depth checks on a synthetic Failed ResultSheet retaining stale fields:
        let mut stale_failed =
            ResultSheet::new(AnalysisSpec::new("fake_lin", "d", AnalysisKind::NonlinearRegression(NonlinearFitSpec::new("straight_line"))).unwrap())
                .unwrap();
        stale_failed.status = ResultStatus::Failed { code: ErrorCode::SolverFailed, message: "synthetic solver error".into() };
        stale_failed.scalars.push(ResultScalarEntry { key: "Slope".into(), data_set_index: None, value: 42.0, units: None });
        stale_failed.analyzable_data = Some(xy_sheet("fake_analyzable", "fake_analyzable", "X", &[1.0, 2.0, 3.0], &[("Y", &[9.0, 9.0, 9.0])]));
        stale_failed.tabs.push(ResultTab {
            id: "t0".into(),
            title: "Stale Tab".into(),
            kind: ResultTabKind::MainSummary,
            column_headers: vec!["Col".into()],
            row_labels: vec!["Row".into()],
            rows: vec![vec![ResultCell::Text("STALE_TABLE_TOKEN".into())]],
            footnotes: Vec::new(),
        });
        stale_failed.fitted_curves.push(FittedCurveOverlay {
            data_set_index: 0,
            equation_id: "straight_line".into(),
            converged: true,
            ambiguous: false,
            points: vec![CurveSamplePoint { x: 1.0, y: 2.0, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None }],
        });
        assert!(stale_failed.lookup_scalar("Slope", None).is_none());

        let dummy_ds = s2.document().data_sheets[0].clone();
        let failed_sheets = [stale_failed.clone()];
        let hook = HookSource::ResultScalar { result_sheet_id: SheetId::new("fake_lin"), parameter_key: "Slope".into(), data_set_index: None };
        let tr_ctx = TransformContext {
            info_sheet: None,
            info_sheets: &[],
            result_sheets: &failed_sheets,
            data_sheets: std::slice::from_ref(&dummy_ds),
            selected_data_sets: Vec::new(),
            output_id: None,
            output_title: None,
        };
        assert!(tr_ctx.resolve_hook(&hook, &dummy_ds).unwrap_err().to_string().contains("failed"));
        let fit_hooks = HookContext {
            info_sheets: &[],
            result_sheets: &failed_sheets,
            data_sheets: std::slice::from_ref(&dummy_ds),
            primary_info_sheet_id: None,
            visited_sheets: HashSet::new(),
        };
        assert!(fit_hooks.resolve(&hook).unwrap_err().to_string().contains("failed"));

        // Chart XY consumers must reject Failed sheets.
        let mut check_doc = ProjectDocument::new("chart-check").unwrap();
        check_doc.add_data_sheet(dummy_ds.clone()).unwrap();
        check_doc.add_result_sheet(stale_failed).unwrap();

        let mut gsheet = GraphSheet::new_uninitialized_for_data("g-fail", &dummy_ds).unwrap();
        gsheet.initialized = true;
        gsheet.spec.series[0].regression_overlay = Some(RegressionOverlaySpec {
            result_sheet_id: SheetId::new("fake_lin"),
            sample_segments: 32,
            show_confidence_band: false,
            show_prediction_band: false,
            shaded_ribbon: false,
        });
        gsheet.spec.annotations.push(GraphAnnotation::EmbeddedResultTable {
            result_sheet_id: SheetId::new("fake_lin"),
            tab_id: None,
            bounds_pt: RectPt::new(10.0, 10.0, 140.0, 80.0),
            selected_rows: None,
            selected_cols: None,
            style: EmbeddedTableStyle::default(),
        });
        let scene = compile_graph(&gsheet, &check_doc).unwrap();
        assert!(
            scene.warnings.iter().any(|w| w.code == "failed_regression_result") && !format!("{:?}", scene.primitives).contains("STALE_TABLE_TOKEN")
        );

        let mut g_src = GraphSheet::new_uninitialized_for_data("g-fail-src", &dummy_ds).unwrap();
        g_src.initialized = true;
        g_src.spec.series[0].source_sheet_id = SheetId::new("fake_lin");
        assert!(compile_graph(&g_src, &check_doc).unwrap().plotted_points.is_empty());

        // Linked DataSheet inside DAG must refuse Failed upstream ResultSheet.
        let mut linked_ds = xy_sheet("d-linked", "d-linked", "X", &[1.0, 2.0], &[("Y", &[0.0, 0.0])]);
        linked_ds.linked_regions.push(LinkedDataRegion {
            id: "link-1".into(),
            spec: ImportLinkSpec {
                source: LinkSource::InternalSheet {
                    sheet_id: SheetId::new("tr"),
                    kind: InternalLinkKind::AnalyzableResultSheet,
                    tab_id: None,
                    range: SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(1, 1, 0)),
                },
                filter: ImportFilterSpec::default(),
                placement: ImportPlacementSpec::default(),
            },
            target_range: SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(1, 1, 0)),
            provenance_summary: "from tr".into(),
        });
        let mut dag_doc = s2.document().clone();
        dag_doc.add_data_sheet(linked_ds).unwrap();
        assert!(recalculate_project_with_report(&mut dag_doc).unwrap_err().to_string().contains("failed"));
    }

    #[test]
    fn sec03_03_dag_transform_multi_info_sheet_and_rejects_dirty_result_scalar() {
        let mut ds = xy_sheet("d", "d", "X", &[1.0, 2.0], &[("Y", &[10.0, 20.0])]);
        ds.info_sheet_id = Some(SheetId::new("info-a"));
        let mut info_a = InfoSheet::new_preseeded("info-a", "Info A").unwrap();
        info_a.set_constant("Scale", ConstantValue::Number(10.0), None).unwrap();
        let mut info_b = InfoSheet::new_preseeded("info-b", "Info B").unwrap();
        info_b.set_constant("Scale", ConstantValue::Number(100.0), None).unwrap();

        let mut doc = ProjectDocument::new("sec03-03").unwrap();
        doc.add_info_sheet(info_a).unwrap();
        doc.add_info_sheet(info_b).unwrap();
        doc.add_data_sheet(ds.clone()).unwrap();

        for (rid, info_id) in [("tr-b", Some(SheetId::new("info-b"))), ("tr-a", None)] {
            let spec = AnalysisSpec::new(
                rid,
                "d",
                AnalysisKind::Transform(TransformAnalysisSpec::Normalize {
                    zero_anchor: NormalizeAnchor::FixedValue(0.0),
                    hundred_anchor: NormalizeAnchor::Hooked(HookSource::InfoConstant {
                        info_sheet_id: info_id,
                        constant_name: String::from("Scale"),
                    }),
                    output_percent: true,
                    per_data_set: true,
                }),
            )
            .unwrap();
            doc.add_result_sheet(ResultSheet::new(spec).unwrap()).unwrap();
        }
        recalculate_project_with_report(&mut doc).unwrap();

        for (rid, expected) in [("tr-b", 10.0), ("tr-a", 100.0)] {
            let TableArchetype::Xy(xy) = &doc.result_sheet(&SheetId::new(rid)).unwrap().analyzable_data.as_ref().unwrap().archetype else {
                panic!("expected XY")
            };
            assert_approx_eq(xy.data_sets[0].cells[0][0].active_number().unwrap(), expected, 1e-12, 0.0, rid);
        }

        // Stale Dirty upstream ResultSheet scalar hook must be rejected by TransformContext::resolve_hook.
        let mut dirty_res = ResultSheet::new(
            AnalysisSpec::new("up", "d", AnalysisKind::Transform(TransformAnalysisSpec::Transpose { swap_row_and_column_titles: false })).unwrap(),
        )
        .unwrap();
        dirty_res.status = ResultStatus::Dirty;
        dirty_res.scalars.push(ResultScalarEntry { key: String::from("Peak"), value: 42.0, units: None, data_set_index: None });
        let ctx = TransformContext { result_sheets: std::slice::from_ref(&dirty_res), ..TransformContext::default() };
        let dirty_spec = TransformAnalysisSpec::Normalize {
            zero_anchor: NormalizeAnchor::FixedValue(0.0),
            hundred_anchor: NormalizeAnchor::Hooked(HookSource::ResultScalar {
                result_sheet_id: SheetId::new("up"),
                parameter_key: String::from("Peak"),
                data_set_index: None,
            }),
            output_percent: true,
            per_data_set: true,
        };
        let err = curvebook_transform::execute_transform(&ds, &dirty_spec, &ctx).unwrap_err();
        assert!(matches!(err, curvebook_transform::TransformError::MissingHook { .. }) && err.to_string().contains("dirty"));
    }
}

mod incremental_recalc_and_select {
    use crate::common::{cell_num, ok_cmd as ok, rs, run_cmds, scalar as doc_scalar, xy_sheet};
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, ConstantValue, DataSheet, GraphSheet, HookSource, InfoSheet, LinearRegressionSpec, NonlinearFitSpec,
        NormalizeAnchor, ParameterRule, ParameterScope, ProjectDocument, ResultScalarEntry, ResultSheet, SheetId, TransformAnalysisSpec,
    };
    use curvebook_engine::{Session, cmd, cmd::Effects, dag};
    use serde_json::json;

    fn make_linear_xy(id: &str, title: &str, slope: f64, intercept: f64) -> DataSheet {
        let ys: Vec<f64> = (1..=5).map(|i| slope * (i as f64) + intercept).collect();
        xy_sheet(id, title, "X", &[1.0, 2.0, 3.0, 4.0, 5.0], &[("10.0", &ys)])
    }

    fn plant_sentinels(session: &Session, ids: &[&str]) -> Session {
        let mut doc = session.document().clone();
        for rid in ids {
            let r = doc.result_sheet_mut(&SheetId::new(*rid)).unwrap();
            r.scalars.retain(|s| s.key != "__untouched__");
            r.scalars.push(ResultScalarEntry { key: String::from("__untouched__"), data_set_index: None, value: 98765.0, units: None });
        }
        Session::from_document(doc)
    }

    fn has_sentinel(session: &Session, res_id: &str) -> bool {
        rs(session, res_id).scalars.iter().any(|s| s.key == "__untouched__")
    }

    fn hook_rule(name: &str, h: HookSource) -> ParameterRule {
        ParameterRule {
            name: name.to_owned(),
            scope: ParameterScope::HookedConstant(h),
            initial_override: None,
            lower_bound: None,
            upper_bound: None,
        }
    }

    fn setup_s07_12_session() -> Session {
        let mut doc = ProjectDocument::new("DAG Incremental").unwrap();
        let mut info_c = InfoSheet::new_preseeded("info-c", "Info C").unwrap();
        info_c.set_constant("Scale", ConstantValue::Number(100.0), None).unwrap();
        info_c.set_constant("Multiplier", ConstantValue::Number(2.0), None).unwrap();
        info_c.linked_data_sheets.push(SheetId::new("data-c"));
        doc.add_info_sheet(info_c).unwrap();

        doc.add_data_sheet(make_linear_xy("data-a", "Table A", 2.0, 1.0)).unwrap();
        doc.add_data_sheet(make_linear_xy("data-b", "Table B", 3.0, 0.0)).unwrap();
        let mut ds_c = make_linear_xy("data-c", "Table C", 1.5, 0.5);
        ds_c.info_sheet_id = Some(SheetId::new("info-c"));
        doc.add_data_sheet(ds_c).unwrap();
        doc.add_data_sheet(make_linear_xy("data-d", "Table D", 0.0, 0.0)).unwrap();

        doc.add_result_sheet(
            ResultSheet::new(AnalysisSpec::new("res-a", "data-a", AnalysisKind::LinearRegression(LinearRegressionSpec::default())).unwrap()).unwrap(),
        )
        .unwrap();
        doc.add_result_sheet(
            ResultSheet::new(
                AnalysisSpec::new(
                    "res-c",
                    "data-c",
                    AnalysisKind::Transform(TransformAnalysisSpec::Normalize {
                        zero_anchor: NormalizeAnchor::FixedValue(0.0),
                        hundred_anchor: NormalizeAnchor::Hooked(HookSource::InfoConstant {
                            info_sheet_id: None,
                            constant_name: String::from("Scale"),
                        }),
                        output_percent: true,
                        per_data_set: false,
                    }),
                )
                .unwrap(),
            )
            .unwrap(),
        )
        .unwrap();

        let mut nl = NonlinearFitSpec::new("straight_line");
        nl.parameter_rules.push(hook_rule("Slope", HookSource::InfoConstant { info_sheet_id: None, constant_name: String::from("Multiplier") }));
        doc.add_result_sheet(ResultSheet::new(AnalysisSpec::new("res-c2", "res-c", AnalysisKind::NonlinearRegression(nl)).unwrap()).unwrap())
            .unwrap();

        let mut nl_title = NonlinearFitSpec::new("straight_line");
        nl_title.parameter_rules.push(hook_rule("Slope", HookSource::ColumnTitleValue { data_sheet_id: SheetId::new("data-c"), data_set_index: 0 }));
        doc.add_result_sheet(
            ResultSheet::new(AnalysisSpec::new("res-title", "data-c", AnalysisKind::NonlinearRegression(nl_title)).unwrap()).unwrap(),
        )
        .unwrap();

        dag::recalculate_project(&mut doc).unwrap();
        let mut session = Session::from_document(doc);
        run_cmds(
            &mut session,
            &[
                ("table.pasteLink", json!({ "source_sheet_id": "data-c", "target_sheet_id": "data-d" })),
                ("analysis.add", json!({ "sheet_id": "res-d", "source_sheet_id": "data-d", "kind": "linear_regression" })),
            ],
        );
        session
    }

    #[test]
    fn r1_s07_12_dirty_incremental_recalc_closure_and_isolation() {
        let all = ["res-a", "res-c", "res-c2", "res-title", "res-d"];
        let mut session = plant_sentinels(&setup_s07_12_session(), &all);

        let edit_b = ok(&mut session, "table.setCell", json!({ "sheet_id": "data-b", "row": 0, "col": 0, "value": 99.0 }));
        assert_eq!((edit_b.payload["recalculated_sheets"].as_u64(), edit_b.payload["refreshed_links"].as_u64()), (Some(0), Some(0)));
        assert!(all.iter().all(|r| has_sentinel(&session, r)));

        let edit_a = ok(&mut session, "table.setCell", json!({ "sheet_id": "data-a", "row": 4, "col": 0, "value": 20.0 }));
        assert_eq!(edit_a.payload["recalculated_sheets"], json!(1));
        assert!(!has_sentinel(&session, "res-a") && all[1..].iter().all(|r| has_sentinel(&session, r)));

        let mut session = plant_sentinels(&session, &["res-a"]);
        let edit_c = ok(&mut session, "table.setCell", json!({ "sheet_id": "data-c", "row": 4, "col": 0, "value": 18.0 }));
        assert_eq!((edit_c.payload["recalculated_sheets"].as_u64(), edit_c.payload["refreshed_links"].as_u64()), (Some(5), Some(1)));
        assert!(has_sentinel(&session, "res-a") && all[1..].iter().all(|r| !has_sentinel(&session, r)));
    }

    #[test]
    fn r1_s07_12_info_title_freeze_and_explicit_force_recalc() {
        let mut doc = setup_s07_12_session().document().clone();
        let mut info_extra = InfoSheet::new_preseeded("info-standalone", "Standalone Info").unwrap();
        info_extra.set_constant("SlopeOverride", ConstantValue::Number(4.0), None).unwrap();
        let mut nl_extra = NonlinearFitSpec::new("straight_line");
        nl_extra.parameter_rules.push(hook_rule(
            "Slope",
            HookSource::InfoConstant { info_sheet_id: Some(SheetId::new("info-standalone")), constant_name: String::from("SlopeOverride") },
        ));
        doc.add_info_sheet(info_extra).unwrap();
        doc.add_result_sheet(
            ResultSheet::new(AnalysisSpec::new("res-standalone", "data-b", AnalysisKind::NonlinearRegression(nl_extra)).unwrap()).unwrap(),
        )
        .unwrap();
        dag::recalculate_project(&mut doc).unwrap();

        let base_ids = ["res-a", "res-c", "res-c2", "res-title", "res-d"];
        let mut session = plant_sentinels(&Session::from_document(doc), &base_ids);
        assert_eq!(
            ok(&mut session, "info.setConstant", json!({ "sheet_id": "info-standalone", "name": "SlopeOverride", "value": 7.0 })).payload["recalculated_sheets"],
            json!(1)
        );
        assert!(base_ids.iter().all(|r| has_sentinel(&session, r)));

        let mut session = plant_sentinels(&session, &["res-a", "res-standalone"]);
        assert_eq!(
            ok(&mut session, "info.setConstant", json!({ "sheet_id": "info-c", "name": "Scale", "value": 50.0 })).payload["recalculated_sheets"],
            json!(5)
        );
        assert!(has_sentinel(&session, "res-a") && has_sentinel(&session, "res-standalone"));

        assert!(
            ok(&mut session, "table.setTitles", json!({ "sheet_id": "data-c", "titles": ["25.0"] })).payload["recalculated_sheets"].as_u64().unwrap()
                >= 1
        );
        assert!(has_sentinel(&session, "res-a") && (doc_scalar(&session, "res-title", "Slope") - 25.0).abs() < 1e-6);

        ok(&mut session, "sheet.freeze", json!({ "sheet_id": "data-d" }));
        let slope_frozen = doc_scalar(&session, "res-d", "Slope");
        assert_eq!(
            ok(&mut session, "table.setCell", json!({ "sheet_id": "data-c", "row": 4, "col": 0, "value": 42.0 })).payload["refreshed_links"],
            json!(0)
        );
        assert!((doc_scalar(&session, "res-d", "Slope") - slope_frozen).abs() < 1e-12);

        assert!(ok(&mut session, "sheet.unfreeze", json!({ "sheet_id": "data-d" })).payload["recalculated_sheets"].as_u64().unwrap() >= 1);
        assert!((doc_scalar(&session, "res-d", "Slope") - slope_frozen).abs() > 1.0);

        let all_six = ["res-a", "res-c", "res-c2", "res-title", "res-d", "res-standalone"];
        let mut session = plant_sentinels(&session, &all_six);
        assert!(ok(&mut session, "project.recalculate", json!({})).payload["recalculated_sheets"].as_u64().unwrap() >= 6);
        assert!(all_six.iter().all(|r| !has_sentinel(&session, r)));
    }

    #[test]
    fn r1_s07_13_sheet_select_non_mutating_preserves_dirty_undo_and_redo() {
        let spec = cmd::registry().get("sheet.select").expect("sheet.select");
        assert!(!spec.effects.contains(Effects::MUTATES_DOCUMENT) && spec.effects.contains(Effects::CHANGES_UI_STATE | Effects::IDEMPOTENT));

        let mut doc = ProjectDocument::new("Select Test").unwrap();
        doc.add_data_sheet(make_linear_xy("data-1", "D1", 1.0, 0.0)).unwrap();
        doc.add_data_sheet(make_linear_xy("data-2", "D2", 2.0, 0.0)).unwrap();
        doc.add_graph_sheet(GraphSheet::new_uninitialized_for_data("graph-1", &doc.data_sheets[0]).unwrap()).unwrap();
        doc.active_sheet_id = Some(SheetId::new("data-1"));
        doc.family_anchor_sheet_id = Some(SheetId::new("data-1"));

        let mut session = Session::from_document(doc);
        let sel_nav = ok(&mut session, "sheet.select", json!({ "sheet_id": "data-2", "mode": "navigator" }));
        assert!(!sel_nav.mutated && !session.is_dirty() && session.undo_depth() == 0);
        assert_eq!(
            (&session.document().active_sheet_id, &session.document().family_anchor_sheet_id),
            (&Some(SheetId::new("data-2")), &Some(SheetId::new("data-2")))
        );

        let sel_fam = ok(&mut session, "sheet.select", json!({ "sheet_id": "graph-1", "mode": "family" }));
        assert!(!sel_fam.mutated && !session.is_dirty() && session.undo_depth() == 0);
        assert_eq!(
            (&session.document().active_sheet_id, &session.document().family_anchor_sheet_id),
            (&Some(SheetId::new("graph-1")), &Some(SheetId::new("data-2")))
        );

        ok(&mut session, "table.setCell", json!({ "sheet_id": "data-1", "row": 0, "col": 0, "value": 77.5 }));
        ok(&mut session, "sheet.select", json!({ "sheet_id": "data-2" }));
        assert!(session.is_dirty() && session.undo_depth() == 1);

        assert!(
            session.undo().unwrap() && session.undo_depth() == 0 && session.redo_depth() == 1 && cell_num(&session, "data-1", 0, 0, 0) == Some(1.0)
        );
        assert!(!ok(&mut session, "sheet.select", json!({ "sheet_id": "data-1", "mode": "navigator" })).mutated && session.redo_depth() == 1);
        assert!(session.redo().unwrap() && cell_num(&session, "data-1", 0, 0, 0) == Some(77.5));
    }
}

mod extract_tab_and_paste_link_guards {
    use crate::common::{assert_err_code, col_sheet, ds, ok_payload as ok_cmd, rs, run_cmds, session_with};
    use curvebook_doc::{ErrorCode, LinkSource, ResultCell, TableArchetype};
    use curvebook_engine::Session;
    use serde_json::json;
    use std::error::Error;

    type TestResult = Result<(), Box<dyn Error>>;

    fn find_tab_metric(session: &Session, res_id: &str, metric_label: &str) -> Option<f64> {
        let tab = rs(session, res_id).tabs.first()?;
        let idx = tab.row_labels.iter().position(|lbl| lbl.eq_ignore_ascii_case(metric_label))?;
        tab.rows.get(idx)?.iter().find_map(ResultCell::as_f64)
    }

    #[test]
    fn audit_97_extract_result_tab_refreshes_labels_and_grows_columns() -> TestResult {
        let mut session = session_with(
            "Audit 97",
            vec![col_sheet("src", "Source", &[("A", &[10.0, 11.0, 12.0, 13.0]), ("B", &[20.0, 21.0, 22.0, 23.0]), ("C", &[40.0, 41.0, 42.0, 43.0])])],
        );
        run_cmds(
            &mut session,
            &[
                ("stats.run", json!({ "sheet_id": "anova", "source_sheet_id": "src", "kind": "one_way_anova", "multiplicity": "tukey" })),
                ("sheet.extractResultTab", json!({ "result_sheet_id": "anova", "tab_id": "multiple-comparisons", "sheet_id": "mc-ext" })),
            ],
        );
        assert!(
            matches!(ds(&session, "mc-ext").linked_regions[0].spec.source, LinkSource::InternalSheet { range, .. } if range.end.col == 1_000_000)
        );

        ok_cmd(&mut session, "table.setTitles", json!({ "sheet_id": "src", "titles": ["Vehicle", "Low", "High"] }))?;
        let TableArchetype::MultipleVariables(ext_mv) = &ds(&session, "mc-ext").archetype else { return Err("expected MV".into()) };
        assert!(ext_mv.row_titles.iter().any(|l| l.contains("Vehicle") && l.contains("Low")) && !ext_mv.row_titles.iter().any(|l| l == "A vs. B"));

        ok_cmd(
            &mut session,
            "table.importCsv",
            json!({ "sheet_id": "src", "archetype": "column", "replace": true, "csv": "Vehicle,Low\n10,20\n11,21\n12,22\n" }),
        )?;
        let TableArchetype::MultipleVariables(shrunk_mv) = &ds(&session, "mc-ext").archetype else { return Err("expected MV".into()) };
        assert_eq!((shrunk_mv.row_titles[0].as_str(), shrunk_mv.row_titles[1].as_str()), ("Vehicle vs. Low", ""));

        let mut s2 = session_with("Tab Width", vec![col_sheet("d2", "Data2", &[("G1", &[1.0, 2.0, 3.0]), ("G2", &[10.0, 11.0, 12.0])])]);
        run_cmds(
            &mut s2,
            &[
                ("stats.run", json!({ "sheet_id": "desc-dyn", "source_sheet_id": "d2", "kind": "descriptive_stats" })),
                ("sheet.extractResultTab", json!({ "result_sheet_id": "desc-dyn", "sheet_id": "ext-dyn", "archetype": "column" })),
                (
                    "table.importCsv",
                    json!({ "sheet_id": "d2", "archetype": "column", "replace": true, "csv": "New1,New2,New3\n10,20,30\n11,21,31\n12,22,32\n" }),
                ),
            ],
        );
        let TableArchetype::Column(ext2_col) = &ds(&s2, "ext-dyn").archetype else { return Err("expected Column".into()) };
        assert_eq!((ext2_col.data_sets.len(), ext2_col.data_sets[0].title.as_str(), ext2_col.data_sets[2].title.as_str()), (3, "New1", "New3"));
        assert!(
            find_tab_metric(&s2, "desc-dyn", "Mean") == Some(11.0) && ext2_col.data_sets[2].cells.iter().any(|r| r[0].active_number() == Some(31.0))
        );
        Ok(())
    }

    #[test]
    fn audit_98_paste_link_rejects_overlap_and_duplicate_link_ids() -> TestResult {
        let mut session = session_with(
            "Audit 98",
            vec![
                col_sheet("src1", "src1", &[("A", &[10.0, 11.0])]),
                col_sheet("src2", "src2", &[("A", &[20.0, 21.0])]),
                col_sheet("dst", "Dest", &[("A", &[]), ("B", &[])]),
            ],
        );
        ok_cmd(
            &mut session,
            "table.pasteLink",
            json!({ "source_sheet_id": "src1", "target_sheet_id": "dst", "start_row": 0, "start_col": 0, "link_id": "link-1" }),
        )?;
        assert_err_code(
            &mut session,
            "table.pasteLink",
            json!({ "source_sheet_id": "src2", "target_sheet_id": "dst", "start_row": 0, "start_col": 0, "link_id": "link-2" }),
            ErrorCode::Conflict,
        );
        assert_err_code(
            &mut session,
            "table.pasteLink",
            json!({ "source_sheet_id": "src2", "target_sheet_id": "dst", "start_row": 0, "start_col": 1, "link_id": "link-1" }),
            ErrorCode::Conflict,
        );
        ok_cmd(&mut session, "table.pasteLink", json!({ "source_sheet_id": "src2", "target_sheet_id": "dst", "start_row": 0, "start_col": 1 }))?;
        assert_eq!(ds(&session, "dst").linked_regions.len(), 2);

        let mut s3 = session_with(
            "InsertShift",
            vec![
                col_sheet("s1", "S1", &[("A", &[1.0, 2.0])]),
                col_sheet("s2", "S2", &[("A", &[1.0, 2.0])]),
                col_sheet("dl", "DestLow", &[("A", &[0.0, 0.0, 0.0, 99.0, 0.0])]),
            ],
        );
        ok_cmd(&mut s3, "table.pasteLink", json!({ "source_sheet_id": "s1", "target_sheet_id": "dl", "start_row": 3, "start_col": 0 }))?;
        assert_err_code(
            &mut s3,
            "table.pasteLink",
            json!({ "source_sheet_id": "s2", "target_sheet_id": "dl", "start_row": 0, "start_col": 0, "mode": "insert_rows" }),
            ErrorCode::Conflict,
        );
        Ok(())
    }
}

mod calc_var_and_link_spec_validation {

    use curvebook_doc::{Cell, CellCoord, CellValue, DataSheet, ErrorCode, SubcolumnMode, TableArchetype, XColumnMode, XyTable};
    use std::error::Error;

    use crate::common::{assert_bad_input, assert_err_code, col_sheet, ds, mv_sheet, ok_payload as ok_cmd, session_with};
    use serde_json::json;

    type TestResult = Result<(), Box<dyn Error>>;

    fn seed_xy_sheet(id: &str, title: &str, data_sets: usize, y_sub: SubcolumnMode, rows: usize) -> Result<DataSheet, Box<dyn Error>> {
        let mut xy = XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single }, y_sub, data_sets, rows)?;
        let subs = y_sub.subcolumn_count();
        for r in 0..rows {
            xy.x_cells[r][0] = Cell::number((r + 1) as f64);
            for c in 0..data_sets {
                for s in 0..subs {
                    xy.data_sets[c].cells[r][s] = Cell::number(((c + 1) * 10 + r) as f64 + s as f64 * 0.1);
                }
            }
        }
        Ok(DataSheet::new(id, title, TableArchetype::Xy(xy))?)
    }

    #[test]
    fn fa_sec12_04_set_calculated_variable_rejects_linked_region_overlap() -> TestResult {
        let src = mv_sheet(
            "src",
            "Source",
            &[],
            &[("X", None, &vec![Cell::empty(); 3]), ("LinkedSrc", None, &[Cell::number(10.0), Cell::number(20.0), Cell::number(30.0)])],
        );
        let dst = mv_sheet(
            "dst",
            "Dest",
            &[],
            &[("VarA", None, &[Cell::number(1.0), Cell::number(2.0), Cell::number(3.0)]), ("LinkedCol", None, &vec![Cell::empty(); 3])],
        );
        let mut session = session_with("SEC12-04", vec![src, dst]);
        ok_cmd(
            &mut session,
            "table.pasteLink",
            json!({ "source_sheet_id": "src", "target_sheet_id": "dst", "source_range": { "start": { "row": 0, "col": 1 }, "end": { "row": 2, "col": 1 } }, "start_row": 0, "start_col": 1 }),
        )?;
        assert_err_code(
            &mut session,
            "table.setCalculatedVariable",
            json!({ "sheet_id": "dst", "col": 1, "formula": "[VarA] * 3" }),
            ErrorCode::Conflict,
        );
        assert_err_code(
            &mut session,
            "table.setCalculatedVariable",
            json!({ "sheet_id": "dst", "title": "LinkedCol", "formula": "[VarA] * 3" }),
            ErrorCode::Conflict,
        );
        ok_cmd(&mut session, "table.setCalculatedVariable", json!({ "sheet_id": "dst", "title": "UnlinkedCalc", "formula": "[VarA] * 2" }))?;
        assert_eq!(ds(&session, "dst").archetype.data_cell(CellCoord::new(0, 1, 0)).map(|c| &c.value), Some(&CellValue::Number(10.0)));
        Ok(())
    }

    #[test]
    fn fa_sec12_08_paste_link_rejects_malformed_link_spec_instead_of_fallback() -> TestResult {
        let mut session =
            session_with("SEC12-08", vec![seed_xy_sheet("src", "Source", 1, SubcolumnMode::Single, 3)?, col_sheet("dst", "Dest", &[("A", &[])])]);
        assert_bad_input(&mut session, "table.pasteLink", json!({ "target_sheet_id": "dst", "source_sheet_id": "src", "link_spec": { "bogus": 1 } }));
        assert!(ds(&session, "dst").linked_regions.is_empty());
        Ok(())
    }
}

mod analyzable_result_paste_link {

    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, CellCoord, ColumnDesignHint, ColumnTable, DataSheet, InternalLinkKind, LinkSource, MultipleVariablesTable,
        ProjectDocument, ResultSheet, SheetCellRange, TableArchetype, TransformAnalysisSpec,
    };
    use curvebook_engine::Session;

    use crate::common::{approx_eq, col_sheet, ds, ok_cmd, rs};
    use serde_json::json;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    #[test]
    fn fa_x2_02_analyzable_result_sheet_initial_paste_link_matches_dag_refresh() -> TestResult {
        let mut doc = ProjectDocument::new("FA-X2-02 Analyzable Link Parity")?;
        doc.add_data_sheet(col_sheet("src", "Source Col", &[("Ctrl", &[10.0, 20.0, 30.0]), ("Drug", &[100.0, 200.0, 300.0])]))?;
        doc.add_data_sheet(DataSheet::new(
            "dst",
            "Linked Target",
            TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 2)?),
        )?)?;
        doc.add_result_sheet(ResultSheet::new(AnalysisSpec::new(
            "res-tr",
            "src",
            AnalysisKind::Transform(TransformAnalysisSpec::Transpose { swap_row_and_column_titles: false }),
        )?)?)?;

        let mut session = Session::from_document(doc);
        ok_cmd(&mut session, "project.recalculate", json!({}));
        let res_tr = rs(&session, "res-tr");
        let analyzable_snapshot = res_tr.analyzable_data.as_ref().ok_or("analyzable_data")?.clone();
        let (expected_tab_id, tab_cols, tab_rows) =
            (res_tr.tabs[0].id.clone(), res_tr.tabs[0].column_headers.len().max(1), res_tr.tabs[0].rows.len().max(1));

        ok_cmd(
            &mut session,
            "table.pasteLink",
            json!({ "target_sheet_id": "dst", "source_sheet_id": "res-tr", "source_kind": "AnalyzableResultSheet" }),
        );
        let dst_initial = ds(&session, "dst");
        assert_eq!(dst_initial.linked_regions.len(), 1);
        assert!(
            matches!(&dst_initial.linked_regions[0].spec.source, LinkSource::InternalSheet { kind: InternalLinkKind::AnalyzableResultSheet, tab_id: None, range, .. } if *range == SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(1, 2, 0)))
        );
        let (TableArchetype::Column(init_tbl), TableArchetype::Column(ana_tbl)) = (&dst_initial.archetype, &analyzable_snapshot.archetype) else {
            panic!("expected Column")
        };
        assert_eq!(init_tbl.data_sets.iter().map(|d| &d.cells).collect::<Vec<_>>(), ana_tbl.data_sets.iter().map(|d| &d.cells).collect::<Vec<_>>());
        approx_eq(init_tbl.data_sets[1].cells[0][0].active_number().unwrap(), 20.0, 1e-12, "r0c1");
        approx_eq(init_tbl.data_sets[2].cells[1][0].active_number().unwrap(), 300.0, 1e-12, "r1c2");

        let initial_source = dst_initial.linked_regions[0].spec.source.clone();
        ok_cmd(&mut session, "table.setCell", json!({ "sheet_id": "src", "row": 2, "col": 1, "value": 999.0 }));
        let dst_after = ds(&session, "dst");
        assert_eq!(dst_after.linked_regions[0].spec.source, initial_source);
        let TableArchetype::Column(refreshed_tbl) = &dst_after.archetype else { panic!("expected Column") };
        approx_eq(refreshed_tbl.data_sets[2].cells[1][0].active_number().unwrap(), 999.0, 1e-12, "refreshed r1c2");

        let mut doc2 = session.document().clone();
        doc2.add_data_sheet(DataSheet::new(
            "dst-tab",
            "Tab Target",
            TableArchetype::MultipleVariables(MultipleVariablesTable::new(tab_cols, tab_rows)?),
        )?)?;
        let mut s2 = Session::from_document(doc2);
        ok_cmd(
            &mut s2,
            "table.pasteLink",
            json!({ "target_sheet_id": "dst-tab", "source_sheet_id": "res-tr", "source_kind": "AnalyzableResultSheet", "tab_id": expected_tab_id }),
        );
        assert!(matches!(
            ds(&s2, "dst-tab").linked_regions[0].spec.source,
            LinkSource::InternalSheet { tab_id: Some(_), kind: InternalLinkKind::AnalyzableResultSheet, .. }
        ));
        Ok(())
    }
}

mod extract_tab_and_info_constant_ops {

    use curvebook_doc::{DataSheet, InfoSheet, ProjectDocument, ResultCell, ResultTab, ResultTabKind, SheetId, TableArchetype, VariableRole};

    use curvebook_engine::Session;

    use crate::common::{col_sheet, ds, ok_cmd, run_cmds, session_with};
    use serde_json::json;

    fn seed_two_group_col(id: &str) -> DataSheet {
        col_sheet(id, "TwoGroup", &[("Ctrl", &[10.0, 11.2, 9.8, 10.5, 11.0]), ("Drug", &[15.2, 16.0, 14.8, 17.1, 15.9])])
    }

    #[test]
    fn r2_s07_11_extract_result_tab_control_sanitization_ci_cells_and_locked_label() {
        let mut session = session_with("ExtractTab", vec![seed_two_group_col("col-t")]);
        run_cmds(
            &mut session,
            &[
                ("stats.run", json!({ "source_sheet_id": "col-t", "sheet_id": "res-t", "kind": "unpaired_t" })),
                (
                    "sheet.extractResultTab",
                    json!({ "result_sheet_id": "res-t", "sheet_id": "mv-ext", "title": "Clean\x07 Title", "archetype": "multiple_variables" }),
                ),
            ],
        );
        assert!(!ds(&session, "mv-ext").title.contains('\x07'));
        let check_mv = |s: &Session| {
            let TableArchetype::MultipleVariables(mv) = &ds(s, "mv-ext").archetype else { panic!("expected MV") };
            assert_eq!((mv.variables[0].role, mv.variables[0].role_inferred), (VariableRole::Label, false));
            assert!(
                mv.variables[0].cells.iter().any(|c| matches!(&c.value, curvebook_doc::CellValue::Text(st) if st.contains('[') && st.contains(',')))
            );
        };
        check_mv(&session);
        ok_cmd(&mut session, "table.setCell", json!({ "sheet_id": "col-t", "row": 0, "col": 0, "value": 9.5 }));
        check_mv(&session);

        let mut san_doc = session.document().clone();
        san_doc.result_sheet_mut(&SheetId::new("res-t")).unwrap().tabs.push(ResultTab {
            id: String::from("ctrl-tab"),
            title: String::from("Ctrl Tab"),
            kind: ResultTabKind::MainSummary,
            column_headers: vec![String::from("Val")],
            row_labels: vec![String::from("Row\x07\nOne")],
            rows: vec![vec![ResultCell::Number { value: 4.2, prefix: None, units: None }]],
            footnotes: Vec::new(),
        });
        let mut san_sess = Session::from_document(san_doc);
        ok_cmd(
            &mut san_sess,
            "sheet.extractResultTab",
            json!({ "result_sheet_id": "res-t", "tab_id": "ctrl-tab", "sheet_id": "col-san", "archetype": "column" }),
        );
        let TableArchetype::Column(col_san) = &ds(&san_sess, "col-san").archetype else { panic!("expected Column") };
        assert_eq!(col_san.row_titles[0], "Row One");
    }

    #[test]
    fn r2_s07_14_info_remove_constant_if_exists_noop() {
        let mut doc = ProjectDocument::new("InfoNoop").unwrap();
        doc.add_info_sheet(InfoSheet::new_preseeded("info-1", "Study Info").unwrap()).unwrap();
        let mut session = Session::from_document(doc);
        let out = ok_cmd(&mut session, "info.removeConstant", json!({ "sheet_id": "info-1", "name": "Missing", "if_exists": true }));
        assert!(!out.mutated && out.payload["recalculated_sheets"] == 0 && !session.is_dirty() && session.undo_depth() == 0);
    }
}

mod info_constants_hooks_and_cascade {
    use crate::common::ok_payload as ok_cmd;
    use curvebook_doc::{
        AxisSpec, Cell, ColumnDesignHint, ColumnTable, ConstantValue, DataSheet, GraphAnnotation, GraphSheet, InfoSheet, ProjectDocument, RectPt,
        SheetId, SurvivalTable, TableArchetype,
    };
    use curvebook_engine::Session;
    use serde_json::json;
    use std::error::Error;

    type TestResult = Result<(), Box<dyn Error>>;

    #[test]
    fn rv83_info_set_constant_preserves_units_when_omitted_and_clears_explicitly() -> TestResult {
        let mut doc = ProjectDocument::new("RV83")?;
        let info = InfoSheet::new_preseeded("info-1", "Assay Info")?;
        doc.add_info_sheet(info)?;
        let mut session = Session::from_document(doc);

        ok_cmd(&mut session, "info.setConstant", json!({ "sheet_id": "info-1", "name": "Kd", "value": 12.5, "units": "nM" }))?;
        assert_eq!(
            session.document().info_sheet(&SheetId::new("info-1")).and_then(|i| i.get_constant("Kd")).and_then(|c| c.units.as_deref()),
            Some("nM")
        );

        // Omitting `units` on update must preserve existing "nM".
        ok_cmd(&mut session, "info.setConstant", json!({ "sheet_id": "info-1", "name": "Kd", "value": 13.0 }))?;
        let c = session.document().info_sheet(&SheetId::new("info-1")).and_then(|i| i.get_constant("Kd")).ok_or("missing Kd")?;
        assert_eq!(c.value, ConstantValue::Number(13.0));
        assert_eq!(c.units.as_deref(), Some("nM"));

        // Explicit `null` clears `units`.
        ok_cmd(&mut session, "info.setConstant", json!({ "sheet_id": "info-1", "name": "Kd", "value": 14.0, "units": null }))?;
        assert_eq!(session.document().info_sheet(&SheetId::new("info-1")).and_then(|i| i.get_constant("Kd")).and_then(|c| c.units.as_deref()), None);

        // Explicit empty string clears `units` as well.
        ok_cmd(&mut session, "info.setConstant", json!({ "sheet_id": "info-1", "name": "Kd", "value": 15.0, "units": "uM" }))?;
        ok_cmd(&mut session, "info.setConstant", json!({ "sheet_id": "info-1", "name": "Kd", "value": 16.0, "units": "  " }))?;
        assert_eq!(session.document().info_sheet(&SheetId::new("info-1")).and_then(|i| i.get_constant("Kd")).and_then(|c| c.units.as_deref()), None);
        Ok(())
    }

    #[test]
    fn rv86_cascade_delete_preserves_info_used_by_surviving_power_graph_or_layout() -> TestResult {
        // 1. Graph annotation hook referencing paired info sheet blocks info deletion when cascading d1.
        let mut sess_graph = Session::new();
        ok_cmd(&mut sess_graph, "sheet.createData", json!({ "sheet_id": "d1", "kind": "column", "auto_info": true }))?;
        ok_cmd(&mut sess_graph, "sheet.createData", json!({ "sheet_id": "d2", "kind": "column" }))?;
        ok_cmd(&mut sess_graph, "graph.create", json!({ "sheet_id": "g2", "data_sheet_id": "d2", "kind": "column" }))?;
        let info1_id = sess_graph
            .document()
            .data_sheet(&SheetId::new("d1"))
            .and_then(|d| d.info_sheet_id.as_ref())
            .map(|s| s.as_str().to_owned())
            .ok_or("missing info1")?;
        ok_cmd(
            &mut sess_graph,
            "graph.addAnnotation",
            json!({ "sheet_id": "g2", "kind": "text", "text": format!("Exp {{{{info:{info1_id}:Experiment ID}}}}"), "x_pt": 20.0, "y_pt": 20.0 }),
        )?;
        ok_cmd(&mut sess_graph, "sheet.delete", json!({ "sheet_id": "d1", "cascade": true }))?;
        assert!(sess_graph.document().data_sheet(&SheetId::new("d1")).is_none());
        assert!(sess_graph.document().info_sheet(&SheetId::new(&info1_id)).is_some(), "surviving graph hook must protect info sheet");

        // 2. Surviving Layout text callout protects paired info sheet on cascade delete.
        let mut sess_layout = Session::new();
        ok_cmd(&mut sess_layout, "sheet.createData", json!({ "sheet_id": "d1", "kind": "column", "auto_info": true }))?;
        let info_l_id = sess_layout
            .document()
            .data_sheet(&SheetId::new("d1"))
            .and_then(|d| d.info_sheet_id.as_ref())
            .map(|s| s.as_str().to_owned())
            .ok_or("missing info_l")?;
        ok_cmd(&mut sess_layout, "layout.create", json!({ "sheet_id": "lay-keep" }))?;
        ok_cmd(
            &mut sess_layout,
            "layout.addPanel",
            json!({ "sheet_id": "lay-keep", "kind": "text", "markdown": format!("Proto={{{{info:{info_l_id}:Protocol}}}}") }),
        )?;
        ok_cmd(&mut sess_layout, "sheet.delete", json!({ "sheet_id": "d1", "cascade": true }))?;
        assert!(sess_layout.document().info_sheet(&SheetId::new(&info_l_id)).is_some(), "surviving layout callout must protect info sheet");

        // 3. Surviving PowerAnalysis info_sheet_id protects paired info sheet on cascade delete.
        let mut sess_power = Session::new();
        ok_cmd(&mut sess_power, "sheet.createData", json!({ "sheet_id": "d1", "kind": "column", "auto_info": true }))?;
        ok_cmd(&mut sess_power, "sheet.createData", json!({ "sheet_id": "d2", "kind": "column" }))?;
        let info_p_id = sess_power
            .document()
            .data_sheet(&SheetId::new("d1"))
            .and_then(|d| d.info_sheet_id.as_ref())
            .map(|s| s.as_str().to_owned())
            .ok_or("missing info_p")?;
        ok_cmd(
            &mut sess_power,
            "stats.run",
            json!({
                "sheet_id": "pwr-1",
                "source_sheet_id": "d2",
                "kind": "power",
                "alpha": 0.05,
                "target_power": 0.8,
                "effect_size": 0.5,
                "info_sheet_id": info_p_id
            }),
        )?;
        ok_cmd(&mut sess_power, "sheet.delete", json!({ "sheet_id": "d1", "cascade": true }))?;
        assert!(sess_power.document().info_sheet(&SheetId::new(&info_p_id)).is_some(), "surviving Power analysis must protect info sheet");
        Ok(())
    }

    #[test]
    fn rv87_bare_info_hook_tracking_and_rendering_paired_first() -> TestResult {
        let mut doc = ProjectDocument::new("RV87")?;

        let mut info1 = InfoSheet::new_preseeded("info-1", "First Info")?;
        info1.set_constant("Tag", ConstantValue::Text(String::from("FIRST")), None)?;
        let mut info2 = InfoSheet::new_preseeded("info-2", "Paired Info")?;
        info2.set_constant("Tag", ConstantValue::Text(String::from("SECOND")), None)?;
        doc.add_info_sheet(info1)?;
        doc.add_info_sheet(info2)?;

        let mut d1 = DataSheet::new("d1", "Table 1", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2)?))?;
        d1.info_sheet_id = Some(SheetId::new("info-1"));
        doc.add_data_sheet(d1)?;

        let mut surv = SurvivalTable::new(1, 2)?;
        surv.times[0] = Cell::number(5.0);
        surv.times[1] = Cell::number(10.0);
        surv.cohorts[0].cells[0][0] = Cell::number(1.0);
        surv.cohorts[0].cells[1][0] = Cell::number(1.0);
        let mut d2 = DataSheet::new("d2", "Survival Paired", TableArchetype::Survival(surv))?;
        d2.info_sheet_id = Some(SheetId::new("info-2"));
        doc.add_data_sheet(d2.clone())?;

        let mut gs = GraphSheet::new_uninitialized_for_data("g-surv", &d2)?;
        gs.initialized = true;
        gs.spec.title = String::from("Cohort {{info:Tag}}");
        gs.spec.x_axis = AxisSpec::linear("Time ({{info:Tag}})");
        gs.spec.annotations.push(GraphAnnotation::TextBox {
            bounds_pt: RectPt::new(10.0, 10.0, 100.0, 24.0),
            markdown: String::from("Note={{info:Tag}}"),
            bordered: false,
        });
        doc.add_graph_sheet(gs)?;

        // 1. Dependency tracking uses paired `info-2`, not `info-1`.
        let deps = doc.upstream_dependencies(&SheetId::new("g-surv"));
        assert!(deps.contains(&SheetId::new("info-2")), "expected info-2 in deps: {deps:?}");
        assert!(!deps.contains(&SheetId::new("info-1")), "unexpected info-1 in deps: {deps:?}");

        // 2. Rendering across title, survival axis title, and annotation expands `SECOND` from `info-2`.
        let session = Session::from_document(doc);
        let scene = session.render_sheet_scene(&SheetId::new("g-surv"))?;
        let rendered_texts: Vec<String> = scene
            .primitives
            .iter()
            .filter_map(|p| match p {
                curvebook_chart::ScenePrimitive::Text(t) => Some(t.rich.plain_text()),
                _ => None,
            })
            .collect();
        assert!(rendered_texts.iter().any(|t| t == "Cohort SECOND"), "title texts: {rendered_texts:?}");
        assert!(rendered_texts.iter().any(|t| t == "Time (SECOND)"), "axis texts: {rendered_texts:?}");
        assert!(rendered_texts.iter().any(|t| t == "Note=SECOND"), "annotation texts: {rendered_texts:?}");
        Ok(())
    }

    #[test]
    fn rv90_info_linked_data_sheets_maintained_across_create_duplicate_and_delete() -> TestResult {
        let mut session = Session::new();
        ok_cmd(&mut session, "sheet.createData", json!({ "sheet_id": "d1", "kind": "column", "auto_info": true }))?;
        let info_id = session.document().data_sheet(&SheetId::new("d1")).and_then(|d| d.info_sheet_id.clone()).ok_or("missing info_id")?;
        assert_eq!(session.document().info_sheet(&info_id).map(|i| i.linked_data_sheets.as_slice()), Some([SheetId::new("d1")].as_slice()));

        // Sharing info sheet on second created table adds d2 without duplicating d1.
        ok_cmd(&mut session, "sheet.createData", json!({ "sheet_id": "d2", "kind": "column", "info_sheet_id": info_id.as_str() }))?;
        // Duplicating d1 records d1-copy on the shared info sheet.
        ok_cmd(&mut session, "sheet.duplicate", json!({ "sheet_id": "d1", "new_sheet_id": "d1-copy" }))?;
        let linked = &session.document().info_sheet(&info_id).ok_or("missing info")?.linked_data_sheets;
        assert_eq!(linked, &vec![SheetId::new("d1"), SheetId::new("d2"), SheetId::new("d1-copy")]);

        // Duplicating standalone InfoSheet starts with empty linked_data_sheets.
        ok_cmd(&mut session, "sheet.duplicate", json!({ "sheet_id": info_id.as_str(), "new_sheet_id": "info-standalone" }))?;
        assert!(session.document().info_sheet(&SheetId::new("info-standalone")).ok_or("missing info-standalone")?.linked_data_sheets.is_empty());

        // Duplicating family creates new cloned info linked only to the cloned data sheet.
        let fam_out = ok_cmd(&mut session, "sheet.duplicateFamily", json!({ "sheet_id": "d1", "prefix": "fam2" }))?;
        let fam_data = fam_out["sheet_id"].as_str().ok_or("missing fam2 data")?;
        let fam_info = fam_out["info_sheet_id"].as_str().ok_or("missing fam2 info")?;
        assert_eq!(
            session.document().info_sheet(&SheetId::new(fam_info)).map(|i| i.linked_data_sheets.as_slice()),
            Some([SheetId::new(fam_data)].as_slice())
        );

        // Deleting d1-copy removes it from `linked_data_sheets` cleanly.
        ok_cmd(&mut session, "sheet.delete", json!({ "sheet_id": "d1-copy" }))?;
        let after_del = &session.document().info_sheet(&info_id).ok_or("missing info")?.linked_data_sheets;
        assert_eq!(after_del, &vec![SheetId::new("d1"), SheetId::new("d2")]);
        Ok(())
    }
}
