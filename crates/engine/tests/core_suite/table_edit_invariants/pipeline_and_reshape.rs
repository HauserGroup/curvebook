//! Domain guard tests for pipeline application (`sheet.applyPipeline`), fast-path cell undo,
//! archetype-changing CSV replace, column-expanding paste/import/pasteLink, subcolumn & pipeline
//! layout remapping, Monte Carlo MV group tracking, MV graph level-order overrides, and row/column
//! delete hardening (`F35`–`F43`, `F48`, `F49`).

use super::*;

/// F35: `sheet.applyPipeline` must rebind unindexed per-dataset hooks (`{{result:r:Mean}}` and
/// `NormalizeAnchor::Hooked { data_set_index: None }`) on reordered target columns, remap
/// `ResultSheet`-primary / cross-sheet graph brackets & equations and cloned `LayoutItem::LiveTable`
/// selections, and isolate unscoped `{{info:...}}` hooks from an external donor with 0 `InfoSheet`s.
#[test]
fn f35_apply_pipeline_unindexed_hooks_result_graphs_layouts_and_external_info() {
    // (a) Unindexed `{{result:desc:Mean}}` + `NormalizeAnchor::Hooked { data_set_index: None }`
    // must stay on `Alfa` (13.0) when applied to a target with swapped columns `Bravo, Alfa`.
    let mut s = Session::new();
    ok_cmd(&mut s, "table.importCsv", json!({ "sheet_id": "d1", "archetype": "column", "csv": "Alfa,Bravo\n10,50\n12,52\n14,54\n16,56\n" }));
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "desc", "source_sheet_id": "d1", "kind": "descriptive_stats" }));
    ok_cmd(
        &mut s,
        "transform.run",
        json!({
            "sheet_id": "norm-unidx",
            "source_sheet_id": "d1",
            "kind": "normalize",
            "zero_anchor": { "FixedValue": 0.0 },
            "hundred_anchor": { "Hooked": { "ResultScalar": { "result_sheet_id": "desc", "parameter_key": "Mean", "data_set_index": null } } }
        }),
    );
    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "g-unidx", "data_sheet_id": "d1", "kind": "column" }));
    quote(&mut s, "g-unidx", "Alfa={{result:desc:Mean}}");

    ok_cmd(&mut s, "table.importCsv", json!({ "sheet_id": "d2", "archetype": "column", "csv": "Bravo,Alfa\n50,10\n52,12\n54,14\n56,16\n" }));
    let out = ok_cmd(&mut s, "sheet.applyPipeline", json!({ "donor_sheet_id": "d1", "sheet_id": "d2" }));
    let g_ids: Vec<String> = out.payload["graph_sheet_ids"].as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_owned()).collect();
    let cloned_g = g_ids
        .iter()
        .find(|id| !s.document().graph_sheet(&SheetId::new(id)).unwrap().spec.inline_hooks().is_empty())
        .expect("cloned graph with unindexed result hook");
    let hook = s.document().graph_sheet(&SheetId::new(cloned_g)).unwrap().spec.inline_hooks().into_iter().next().unwrap();
    let quoted = quoted_value(s.document(), &hook).expect("F35(a): resolved unindexed hook value");
    assert!(close(quoted, 13.0), "F35(a): applyPipeline must rebind unindexed {{{{result:desc:Mean}}}} to Alfa (13.0), got {quoted} via {hook:?}");
    let svg = ok_cmd(&mut s, "graph.exportSvg", json!({ "sheet_id": cloned_g })).payload["svg"].as_str().unwrap().to_owned();
    assert!(svg.contains("Alfa=13") && !svg.contains("Alfa=53"), "F35(a): applyPipeline SVG must render `Alfa=13` (not `Alfa=53`)");
    let r_ids: Vec<String> = out.payload["result_sheet_ids"].as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_owned()).collect();
    let cloned_norm_id = r_ids
        .iter()
        .find(|id| matches!(rs(&s, id).analysis.kind, AnalysisKind::Transform(TransformAnalysisSpec::Normalize { .. })))
        .expect("cloned normalize result");
    let norm_ds = rs(&s, cloned_norm_id).analyzable_data.as_ref().expect("cloned normalize analyzable_data");
    let alfa_row0 = match &norm_ds.archetype {
        TableArchetype::Column(col) => {
            let alfa_ds = col.data_sets.iter().find(|ds| ds.title == "Alfa").expect("Alfa col in cloned norm");
            alfa_ds.cells[0][0].active_number().expect("numeric normalized value")
        }
        other => panic!("F35(a): expected Column analyzable_data, got {other:?}"),
    };
    // 10.0 normalized against Alfa mean (13.0) = 76.92%, whereas against Bravo mean (53.0) = 18.87%.
    assert!(
        (alfa_row0 - (10.0 / 13.0 * 100.0)).abs() < 1.0,
        "F35(a): NormalizeAnchor::Hooked {{ data_set_index: None }} shifted from Alfa mean (13.0 -> ~76.92) to {alfa_row0}"
    );

    // (b) ResultSheet-primary graph brackets & equations + cloned LayoutItem::LiveTable remap on applyPipeline.
    let mut sl = Session::new();
    ok_cmd(
        &mut sl,
        "table.importCsv",
        json!({
            "sheet_id": "gd1",
            "archetype": "grouped",
            "replicates": 2,
            "has_row_titles": true,
            "csv": "Row,Alfa,Alfa,Bravo,Bravo\nCtrl,10,12,20,22\nTreated,30,32,40,42\n"
        }),
    );
    ok_cmd(&mut sl, "transform.run", json!({ "sheet_id": "log1", "source_sheet_id": "gd1", "kind": "math", "y_transform": "log10" }));
    ok_cmd(&mut sl, "stats.run", json!({ "sheet_id": "ow1", "source_sheet_id": "gd1", "kind": "two_way_anova", "multiplicity": "bonferroni" }));
    ok_cmd(&mut sl, "graph.create", json!({ "sheet_id": "g-res", "data_sheet_id": "log1", "kind": "grouped" }));
    {
        let mut doc = sl.document().clone();
        let gs = doc.graph_sheet_mut(&SheetId::new("g-res")).unwrap();
        gs.spec.comparisons.push(PairwiseBracketSpec {
            result_sheet_id: SheetId::new("ow1"),
            // Standard 2-way Grouped column marginal indices are `old_rows + col` = 2 (`Alfa`), 3 (`Bravo`).
            group_a: 2,
            group_b: 3,
            style: BracketStyle::Square,
            label_mode: BracketLabelMode::NumericPOrQ,
            hide_if_non_significant: false,
            stroke_width_pt: 0.75,
            font_size_pt: 8.0,
            bracket_step_pt: None,
            cells: None,
        });
        sl = Session::from_document(doc);
    }
    ok_cmd(&mut sl, "layout.create", json!({ "sheet_id": "lay1", "title": "Donor Layout" }));
    ok_cmd(
        &mut sl,
        "edit.pasteResultTable",
        json!({ "source_sheet_id": "gd1", "target_sheet_id": "lay1", "panel_id": "lt-gd", "selected_rows": [0], "selected_cols": [0, 1] }),
    );
    ok_cmd(
        &mut sl,
        "table.importCsv",
        json!({
            "sheet_id": "gd2",
            "archetype": "grouped",
            "replicates": 2,
            "has_row_titles": true,
            "csv": "Row,Bravo,Bravo,Alfa,Alfa\nTreated,40,42,30,32\nCtrl,20,22,10,12\n"
        }),
    );
    let out_l = ok_cmd(&mut sl, "sheet.applyPipeline", json!({ "donor_sheet_id": "gd1", "sheet_id": "gd2", "apply_layouts": true }));
    let lay_ids: Vec<String> = out_l.payload["layout_sheet_ids"].as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_owned()).collect();
    assert!(!lay_ids.is_empty(), "F35(b): applyPipeline with apply_layouts=true must clone donor layout");
    let cloned_lay = sl.document().layout_sheet(&SheetId::new(&lay_ids[0])).unwrap();
    let lt = cloned_lay
        .spec
        .items
        .iter()
        .find_map(|item| match item {
            LayoutItem::LiveTable { selected_rows, selected_cols, .. } => Some((selected_rows.clone(), selected_cols.clone())),
            _ => None,
        })
        .expect("cloned LiveTable item");
    assert_eq!(lt.0.as_deref(), Some(&[1][..]), "F35(b): cloned LiveTable selected_rows must remap Ctrl 0 -> 1");
    assert_eq!(lt.1.as_deref(), Some(&[2, 3][..]), "F35(b): cloned LiveTable selected_cols must remap Alfa [0, 1] -> [2, 3]");
    let g_res_ids: Vec<String> = out_l.payload["graph_sheet_ids"].as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_owned()).collect();
    let cloned_g_res = sl.document().graph_sheet(&SheetId::new(&g_res_ids[0])).unwrap();
    assert_eq!(
        (cloned_g_res.spec.comparisons[0].group_a, cloned_g_res.spec.comparisons[0].group_b),
        (3, 2),
        "F35(b): ResultSheet-primary graph bracket must remap Alfa/Bravo column marginals (2, 3) -> (3, 2)"
    );

    // (c) External donor with 0 InfoSheets and unscoped `{{info:Lot}}` applied into host with an InfoSheet
    // must NOT silently bind to host's InfoSheet constant `HOST-LOT-999`.
    let dir = TempDir::new("te-f35-ext-info");
    let mut donor = Session::new();
    ok_cmd(&mut donor, "table.importCsv", json!({ "sheet_id": "d1", "archetype": "column", "csv": "Alfa,Bravo\n10,20\n12,22\n14,24\n" }));
    ok_cmd(&mut donor, "graph.create", json!({ "sheet_id": "g1", "data_sheet_id": "d1", "kind": "column" }));
    quote(&mut donor, "g1", "Donor lot {{info:Lot}}");
    assert!(donor.document().info_sheets.is_empty(), "donor must have 0 InfoSheets");
    let donor_path = dir.child("donor.curvebook");
    curvebook_format::save_project_file(&donor_path, donor.document()).unwrap();

    let mut host = Session::new();
    ok_cmd(&mut host, "info.create", json!({ "sheet_id": "host-info", "title": "Host Info", "preseeded": false }));
    ok_cmd(&mut host, "info.setConstant", json!({ "sheet_id": "host-info", "name": "Lot", "value": "HOST-LOT-999" }));
    ok_cmd(&mut host, "table.importCsv", json!({ "sheet_id": "target", "archetype": "column", "csv": "Alfa,Bravo\n1,2\n3,4\n5,6\n" }));
    let ext_out =
        ok_cmd(&mut host, "sheet.applyPipeline", json!({ "donor_path": donor_path.to_string_lossy(), "donor_sheet_id": "d1", "sheet_id": "target" }));
    let ext_g = ext_out.payload["graph_sheet_ids"][0].as_str().unwrap();
    let ext_svg = ok_cmd(&mut host, "graph.exportSvg", json!({ "sheet_id": ext_g })).payload["svg"].as_str().unwrap().to_owned();
    assert!(
        !ext_svg.contains("HOST-LOT-999"),
        "F35(c): external applyPipeline donor with 0 InfoSheets must NOT bind unscoped {{{{info:Lot}}}} to host InfoSheet"
    );
}

/// F36: `table.setCell` fast path (`SingleCellDelta`) followed by `edit.undo` must restore
/// remapped `GraphAnnotation::EmbeddedResultTable::selected_rows` and `LayoutItem::LiveTable::selected_rows`.
#[test]
fn f36_set_cell_fast_path_undo_restores_embedded_and_live_table_selected_rows() {
    let mut s = table("multiple_variables", &["Cov", "Y", "Group"], 6, 1);
    let mut edits = Vec::new();
    for (r, (cov, y, g)) in
        [(1.0, 10.0, "A"), (2.0, 12.0, "A"), (3.0, 14.0, "A"), (1.0, 30.0, "B"), (2.0, 33.0, "B"), (3.0, 36.0, "B")].into_iter().enumerate()
    {
        edits.push(json!({ "row": r, "col": 0, "value": cov }));
        edits.push(json!({ "row": r, "col": 1, "value": y }));
        edits.push(json!({ "row": r, "col": 2, "value": g }));
    }
    ok_cmd(&mut s, "table.setCells", json!({ "sheet_id": "d", "edits": edits }));
    ok_cmd(
        &mut s,
        "stats.run",
        json!({ "sheet_id": "anc", "source_sheet_id": "d", "kind": "ancova", "response_column": 1, "group_column": 2, "covariate_columns": [0] }),
    );
    let adj_tab = rs(&s, "anc").tabs.iter().find(|t| t.row_labels == ["A", "B"]).expect("Ancova tab with row labels [A, B]");
    let tab_id = adj_tab.id.clone();

    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "g", "data_sheet_id": "d", "kind": "multiple_variables" }));
    ok_cmd(&mut s, "layout.create", json!({ "sheet_id": "lay", "title": "Fig" }));
    ok_cmd(&mut s, "edit.pasteResultTable", json!({ "source_sheet_id": "anc", "tab_id": tab_id, "target_sheet_id": "g", "selected_rows": [1] }));
    ok_cmd(
        &mut s,
        "edit.pasteResultTable",
        json!({ "source_sheet_id": "anc", "tab_id": tab_id, "target_sheet_id": "lay", "panel_id": "lt-anc", "selected_rows": [1] }),
    );

    let embedded_rows = |s: &Session| {
        s.document()
            .graph_sheet(&SheetId::new("g"))
            .unwrap()
            .spec
            .annotations
            .iter()
            .find_map(|a| match a {
                GraphAnnotation::EmbeddedResultTable { selected_rows, .. } => selected_rows.clone(),
                _ => None,
            })
            .unwrap()
    };
    let live_rows = |s: &Session| {
        s.document()
            .layout_sheet(&SheetId::new("lay"))
            .unwrap()
            .spec
            .items
            .iter()
            .find_map(|i| match i {
                LayoutItem::LiveTable { selected_rows, .. } => selected_rows.clone(),
                _ => None,
            })
            .unwrap()
    };
    assert_eq!(embedded_rows(&s), vec![1]);
    assert_eq!(live_rows(&s), vec![1]);

    // Single-cell edit on row 0 Group `"A"` -> `"B"` flips EntryOrder ["A", "B"] -> ["B", "A"] and remaps selected_rows [1] -> [0].
    ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "d", "row": 0, "col": 2, "value": "B" }));
    assert_eq!(embedded_rows(&s), vec![0], "forward edit must remap EmbeddedResultTable selected_rows to B at index 0");
    assert_eq!(live_rows(&s), vec![0], "forward edit must remap LiveTable selected_rows to B at index 0");

    // Undo restores EntryOrder ["A", "B"]; BOTH selected_rows MUST revert to [1] (`B`), not stay at [0] (`A`)!
    ok_cmd(&mut s, "edit.undo", json!({}));
    assert_eq!(embedded_rows(&s), vec![1], "F36: edit.undo after table.setCell must restore EmbeddedResultTable selected_rows [0] -> [1] (`B`)");
    assert_eq!(live_rows(&s), vec![1], "F36: edit.undo after table.setCell must restore LiveTable selected_rows [0] -> [1] (`B`)");
}

/// F37: XY `Ancova` must ignore its unused MV-only default columns (`response_column`,
/// `group_column`, `covariate_columns`) during `sheet.applyPipeline` and `table.deleteColumns`.
#[test]
fn f37_xy_ancova_ignores_unused_mv_columns_on_apply_pipeline_and_delete() {
    // (a) 2-Y XY table + Ancova applied via sheet.applyPipeline onto a 2-Y XY target must succeed
    // (must NOT fail because unused MV default `covariate_columns: [2]` is OOB on 2-col XY!).
    let mut s = Session::new();
    ok_cmd(
        &mut s,
        "table.importCsv",
        json!({ "sheet_id": "xy1", "archetype": "xy", "csv": "X,Alfa,Bravo\n1,10,20\n2,12,24\n3,14,28\n4,16,32\n5,18,36\n6,20,40\n" }),
    );
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "anc1", "source_sheet_id": "xy1", "kind": "ancova" }));
    ok_cmd(
        &mut s,
        "table.importCsv",
        json!({ "sheet_id": "xy2", "archetype": "xy", "csv": "X,Bravo,Alfa\n1,20,10\n2,24,12\n3,28,14\n4,32,16\n5,36,18\n6,40,20\n" }),
    );
    let out = ok_cmd(&mut s, "sheet.applyPipeline", json!({ "donor_sheet_id": "xy1", "sheet_id": "xy2" }));
    let res_id = out.payload["result_sheet_ids"][0].as_str().unwrap();
    assert_eq!(rs(&s, res_id).status, ResultStatus::UpToDate, "F37(a): 2-Y XY Ancova must succeed across applyPipeline");

    // (b) 3-Y XY table + Ancova selecting [1, 2]: deleting unselected col 0 (`Alfa`) must NOT
    // emit bogus MV-column warnings for unused `response_column`/`covariate_columns`.
    let mut sd = table("xy", &["Alfa", "Bravo", "Carla"], 6, 1);
    ok_cmd(&mut sd, "table.setXCells", json!({ "sheet_id": "d", "start_row": 0, "values": [1, 2, 3, 4, 5, 6] }));
    fill(&mut sd, 6, 3, 1, |r, c, _| json!(value(r, c, 0) + (r + 1) as f64 * (c + 1) as f64));
    ok_cmd(&mut sd, "stats.run", json!({ "sheet_id": "anc", "source_sheet_id": "d", "kind": "ancova", "selected_data_sets": [1, 2] }));
    let del = ok_cmd(&mut sd, "table.deleteColumns", json!({ "sheet_id": "d", "col": 0 }));
    assert_eq!(rs(&sd, "anc").status, ResultStatus::UpToDate);
    assert!(
        !del.warnings.iter().any(|w| w.contains("response_column") || w.contains("group_column") || w.contains("covariate_columns")),
        "F37(b): deleting unselected XY col must not warn about unused MV Ancova fields: {:?}",
        del.warnings
    );
}

/// F38: Archetype-changing `table.importCsv { replace: true }` must clear stale
/// `ComparisonBracket`s and `GraphAnnotation::ModelEquation`s referencing the replaced table.
#[test]
fn f38_archetype_changing_import_csv_replace_drops_stale_brackets_and_equations() {
    let mut s = table("xy", &["Alfa", "Bravo"], 6, 1);
    ok_cmd(&mut s, "table.setXCells", json!({ "sheet_id": "d", "start_row": 0, "values": [1, 2, 3, 4, 5, 6] }));
    fill(&mut s, 6, 2, 1, |r, c, _| json!(value(r, c, 0) + (r + 1) as f64 * (c + 1) as f64));
    ok_cmd(&mut s, "fit.run", json!({ "sheet_id": "fit", "source_sheet_id": "d", "kind": "straight_line" }));
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "anc", "source_sheet_id": "d", "kind": "ancova", "multiplicity": "tukey" }));
    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "g", "data_sheet_id": "d", "kind": "xy" }));
    {
        let mut doc = s.document().clone();
        let gs = doc.graph_sheet_mut(&SheetId::new("g")).unwrap();
        gs.spec.comparisons.push(PairwiseBracketSpec {
            result_sheet_id: SheetId::new("anc"),
            group_a: 0,
            group_b: 1,
            style: BracketStyle::Square,
            label_mode: BracketLabelMode::NumericPOrQ,
            hide_if_non_significant: false,
            stroke_width_pt: 0.75,
            font_size_pt: 8.0,
            bracket_step_pt: None,
            cells: None,
        });
        gs.spec.annotations.push(GraphAnnotation::ModelEquation {
            result_sheet_id: SheetId::new("fit"),
            data_set_index: 1,
            mode: EquationDisplayMode::Substituted,
            bounds_pt: RectPt::new(10.0, 10.0, 120.0, 24.0),
            font_size_pt: 9.0,
            bordered: false,
        });
        s = Session::from_document(doc);
    }

    ok_cmd(&mut s, "table.importCsv", json!({ "sheet_id": "d", "replace": true, "archetype": "column", "csv": "C1,C2\n1,2\n3,4\n5,6\n" }));
    let gs = s.document().graph_sheet(&SheetId::new("g")).unwrap();
    assert!(
        gs.spec.comparisons.is_empty(),
        "F38: archetype-changing importCsv replace must drop stale ComparisonBrackets, got {:?}",
        gs.spec.comparisons
    );
    assert!(
        gs.spec.annotations.iter().all(|a| !matches!(a, GraphAnnotation::ModelEquation { .. })),
        "F38: archetype-changing importCsv replace must drop stale ModelEquation annotations, got {:?}",
        gs.spec.annotations
    );
}

/// F40: `table.deleteColumns` deleting an explicitly selected column of `MultipleRowTTests`
/// on a `Column` table must poison the analysis instead of dropping the column and silently
/// shifting the `mid = len / 2` Group A / Group B split.
#[test]
fn f40_delete_columns_poisons_explicit_multiple_row_t_tests_selected_data_sets() {
    let mut s = table("column", &["A1", "A2", "A3", "B1", "B2", "B3"], 5, 1);
    fill(&mut s, 5, 6, 1, |r, c, _| json!(if c < 3 { 10.0 + r as f64 + c as f64 * 0.2 } else { 40.0 + r as f64 + c as f64 * 0.2 }));
    ok_cmd(
        &mut s,
        "stats.run",
        json!({ "sheet_id": "mrt", "source_sheet_id": "d", "kind": "multiple_row_t_tests", "selected_data_sets": [0, 1, 2, 3, 4, 5] }),
    );
    assert_eq!(rs(&s, "mrt").status, ResultStatus::UpToDate);
    let del = ok_cmd(&mut s, "table.deleteColumns", json!({ "sheet_id": "d", "col": 4 }));
    assert!(del.warnings.iter().any(|w| w.contains("B2")), "F40: deleteColumns warning must name `B2`: {:?}", del.warnings);
    assert!(
        matches!(rs(&s, "mrt").status, ResultStatus::Failed { .. }),
        "F40: deleting selected col `B2` of explicit MultipleRowTTests must fail instead of shifting mid = len / 2, got {:?}",
        rs(&s, "mrt").status
    );
}

/// F41: Multi-column `table.paste` (`append_columns`) preserves `LiveTable::selected_cols` on
/// multi-subcolumn tables, AND column-expanding `table.paste` (`overwrite`), `table.importCsv`
/// (`replace: false`, `overwrite`), and `table.pasteLink` (`append_columns`) pin unselected
/// `MultipleRowTTests` to its original columns.
#[test]
fn f41_paste_import_csv_and_paste_link_column_expansion_invariants() {
    // (a) Multi-col table.paste (append_columns >= 2 cols) on Grouped replicates=2 keeps LiveTable selected_cols.
    let mut sg = table("grouped", &["Alfa", "Bravo"], 3, 2);
    fill(&mut sg, 3, 2, 2, |r, c, k| json!(value(r, c, k)));
    ok_cmd(&mut sg, "layout.create", json!({ "sheet_id": "lay", "title": "Fig" }));
    ok_cmd(
        &mut sg,
        "edit.pasteResultTable",
        json!({ "source_sheet_id": "d", "target_sheet_id": "lay", "panel_id": "lt-g", "selected_cols": [0, 1, 2, 3] }),
    );
    ok_cmd(
        &mut sg,
        "table.paste",
        json!({
            "sheet_id": "d",
            "mode": "append_columns",
            "rows": [[10.0, 11.0, 20.0, 21.0], [12.0, 13.0, 22.0, 23.0], [14.0, 15.0, 24.0, 25.0]]
        }),
    );
    let lt_cols = sg
        .document()
        .layout_sheet(&SheetId::new("lay"))
        .unwrap()
        .spec
        .items
        .iter()
        .find_map(|i| match i {
            LayoutItem::LiveTable { selected_cols, .. } => selected_cols.clone(),
            _ => None,
        })
        .unwrap();
    assert_eq!(lt_cols, vec![0, 1, 2, 3], "F41(a): multi-col table.paste AppendColumns on replicates=2 must not scramble LiveTable selected_cols");

    // (b) Column-expanding paste (overwrite), importCsv (replace:false, overwrite), and pasteLink (append_columns)
    // must pin unselected MultipleRowTTests to [0, 1, 2, 3] without shifting mid = len / 2.
    let mk_mrt = || {
        let mut s = table("column", &["A1", "A2", "B1", "B2"], 5, 1);
        fill(&mut s, 5, 4, 1, |r, c, _| json!(if c < 2 { 10.0 + r as f64 + c as f64 * 0.3 } else { 40.0 + r as f64 + c as f64 * 0.3 }));
        ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "mrt", "source_sheet_id": "d", "kind": "multiple_row_t_tests" }));
        let before = result_facts(s.document(), rs(&s, "mrt"));
        (s, before)
    };

    // 1. table.paste overwrite expanding 4 -> 6 cols
    let (mut sp, before_p) = mk_mrt();
    ok_cmd(
        &mut sp,
        "table.paste",
        json!({ "sheet_id": "d", "mode": "overwrite", "start_col": 4, "rows": [[90, 91], [92, 93], [94, 95], [96, 97], [98, 99]] }),
    );
    assert_eq!(rs(&sp, "mrt").analysis.selected_data_sets, vec![0, 1, 2, 3], "F41(b1): table.paste overwrite expansion must pin MultipleRowTTests");
    assert_eq!(difference(&before_p, &result_facts(sp.document(), rs(&sp, "mrt"))), None, "F41(b1): MultipleRowTTests drifted after paste overwrite");

    // 2. table.importCsv (replace: false, mode: overwrite) expanding 4 -> 6 cols
    let (mut sc, before_c) = mk_mrt();
    ok_cmd(
        &mut sc,
        "table.importCsv",
        json!({ "sheet_id": "d", "replace": false, "mode": "overwrite", "start_col": 4, "csv": "C1,C2\n90,91\n92,93\n94,95\n96,97\n98,99\n" }),
    );
    assert_eq!(rs(&sc, "mrt").analysis.selected_data_sets, vec![0, 1, 2, 3], "F41(b2): importCsv overwrite expansion must pin MultipleRowTTests");
    assert_eq!(difference(&before_c, &result_facts(sc.document(), rs(&sc, "mrt"))), None, "F41(b2): MultipleRowTTests drifted after importCsv");

    // 3. table.pasteLink (mode: append_columns) expanding 4 -> 6 cols
    let (mut sl, before_l) = mk_mrt();
    ok_cmd(&mut sl, "sheet.createData", json!({ "sheet_id": "extra", "kind": "column", "cols": 2, "rows": 5 }));
    ok_cmd(&mut sl, "table.setGroupTitles", json!({ "sheet_id": "extra", "titles": ["C1", "C2"] }));
    let ex_edits: Vec<Value> =
        (0..5).flat_map(|r| (0..2).map(move |c| json!({ "row": r, "col": c, "value": 90.0 + r as f64 * 2.0 + c as f64 }))).collect();
    ok_cmd(&mut sl, "table.setCells", json!({ "sheet_id": "extra", "edits": ex_edits }));
    ok_cmd(&mut sl, "table.pasteLink", json!({ "target_sheet_id": "d", "source_sheet_id": "extra", "mode": "append_columns" }));
    assert_eq!(rs(&sl, "mrt").analysis.selected_data_sets, vec![0, 1, 2, 3], "F41(b3): pasteLink append_columns must pin MultipleRowTTests");
    assert_eq!(difference(&before_l, &result_facts(sl.document(), rs(&sl, "mrt"))), None, "F41(b3): MultipleRowTTests drifted after pasteLink");
}

/// F42: `table.setSubcolumnMode` and `sheet.clonePipeline` (`override_replicates`) must remap
/// `LayoutItem::LiveTable::selected_cols` when replicate subcolumn width `k` changes.
#[test]
fn f42_subcolumn_mode_and_clone_pipeline_remap_live_table_selected_cols() {
    let mk = || {
        let mut s = table("grouped", &["Alfa", "Bravo"], 3, 2);
        fill(&mut s, 3, 2, 2, |r, c, k| json!(value(r, c, k)));
        ok_cmd(&mut s, "layout.create", json!({ "sheet_id": "lay", "title": "Fig" }));
        // Select only Bravo's subcolumns [2, 3] (dataset 1 when k = 2).
        ok_cmd(
            &mut s,
            "edit.pasteResultTable",
            json!({ "source_sheet_id": "d", "target_sheet_id": "lay", "panel_id": "lt-b", "selected_cols": [2, 3] }),
        );
        s
    };

    // (a) table.setSubcolumnMode k: 2 -> 3 shifts Bravo's subcolumns from [2, 3] into [3..6].
    let mut s1 = mk();
    ok_cmd(&mut s1, "table.setSubcolumnMode", json!({ "sheet_id": "d", "subcolumn_mode": "raw_replicates", "replicates": 3, "allow_lossy": true }));
    let cols_after = s1
        .document()
        .layout_sheet(&SheetId::new("lay"))
        .unwrap()
        .spec
        .items
        .iter()
        .find_map(|i| match i {
            LayoutItem::LiveTable { selected_cols, .. } => selected_cols.clone(),
            _ => None,
        })
        .unwrap();
    assert!(
        !cols_after.is_empty() && cols_after.iter().all(|&c| (3..6).contains(&c)),
        "F42(a): setSubcolumnMode (k: 2 -> 3) must remap Bravo LiveTable selected_cols into [3..6], got {cols_after:?}"
    );

    // (b) sheet.clonePipeline with override_replicates: 3 remaps cloned LayoutItem::LiveTable selected_cols.
    let mut s2 = mk();
    let out = ok_cmd(&mut s2, "sheet.clonePipeline", json!({ "sheet_id": "d", "override_replicates": 3, "clone_layouts": true }));
    let lay_id = out.payload["layout_sheet_ids"][0].as_str().unwrap();
    let cloned_cols = s2
        .document()
        .layout_sheet(&SheetId::new(lay_id))
        .unwrap()
        .spec
        .items
        .iter()
        .find_map(|i| match i {
            LayoutItem::LiveTable { selected_cols, .. } => selected_cols.clone(),
            _ => None,
        })
        .unwrap();
    assert!(
        !cloned_cols.is_empty() && cloned_cols.iter().all(|&c| (3..6).contains(&c)),
        "F42(b): clonePipeline (override_replicates: 3) must remap Bravo LiveTable selected_cols into [3..6], got {cloned_cols:?}"
    );
}

/// F43: Monte Carlo MV bootstrap must track unindexed (`data_set_index: None`) scalars by named
/// group without leaking another group when group 0 drops out, and must pin MV `level_numbering`
/// for `Ancova` and `FactorialAnova` so control-less draws fail instead of promoting another group.
#[test]
fn f43_monte_carlo_mv_unindexed_scalar_ancova_and_factorial_track_named_groups() {
    // (a) Unindexed tracked scalar (`data_set_index: None`) on MV NonlinearRegression:
    // `Vehicle` has only 2 rows (slope ~0.5) vs `Drug` 14 rows (slope ~10.0). Draws dropping
    // `Vehicle` must NOT fall back to reading `Drug`'s slope.
    let mut sm = table("multiple_variables", &["X", "Y", "Group"], 16, 1);
    let mut edits = Vec::new();
    for r in 0..2 {
        let x = (r + 1) as f64;
        edits.push(json!({ "row": r, "col": 0, "value": x }));
        edits.push(json!({ "row": r, "col": 1, "value": 1.0 + 0.5 * x }));
        edits.push(json!({ "row": r, "col": 2, "value": "Vehicle" }));
    }
    for r in 2..16 {
        let x = (r - 1) as f64;
        edits.push(json!({ "row": r, "col": 0, "value": x }));
        edits.push(json!({ "row": r, "col": 1, "value": 1.0 + 10.0 * x + (r % 3) as f64 * 0.05 }));
        edits.push(json!({ "row": r, "col": 2, "value": "Drug" }));
    }
    ok_cmd(&mut sm, "table.setCells", json!({ "sheet_id": "d", "edits": edits }));
    ok_cmd(
        &mut sm,
        "fit.run",
        json!({ "sheet_id": "fit-mv", "source_sheet_id": "d", "kind": "straight_line", "mv_x_columns": [0], "mv_y_column": 1, "mv_group_columns": [2] }),
    );
    ok_cmd(
        &mut sm,
        "stats.run",
        json!({
            "sheet_id": "mc-unidx",
            "source_sheet_id": "d",
            "kind": "monte_carlo",
            "seed": 123,
            "iterations": 60,
            "downstream_result_sheet_id": "fit-mv",
            "tracked_scalars": [{ "label": "Vehicle slope", "parameter_key": "Slope" }]
        }),
    );
    let mean_slope = rs(&sm, "mc-unidx").scalars.iter().find(|e| e.key.contains("Mean")).map(|e| e.value).unwrap();
    assert!(
        (mean_slope - 0.5).abs() < 0.35,
        "F43(a): unindexed MC tracked scalar leaked `Drug` slope (~10.0) when `Vehicle` dropped out: mean={mean_slope}"
    );

    // (b) MV Ancova with Dunnett control = 0 (`Vehicle`, only 2 of 18 rows): draws where `Vehicle`
    // drops out MUST fail instead of silently promoting `DrugA` to control_column 0 (so valid_n < 60).
    let mut sa = table("multiple_variables", &["Cov", "Y", "Group"], 18, 1);
    let mut a_edits = Vec::new();
    for (r, (cov, y, g)) in [
        (1.0, 10.0, "Vehicle"),
        (2.0, 11.5, "Vehicle"),
        (1.0, 20.0, "DrugA"),
        (2.0, 21.2, "DrugA"),
        (3.0, 22.8, "DrugA"),
        (4.0, 24.1, "DrugA"),
        (5.0, 25.0, "DrugA"),
        (6.0, 26.3, "DrugA"),
        (7.0, 27.2, "DrugA"),
        (8.0, 28.4, "DrugA"),
        (1.0, 40.0, "DrugB"),
        (2.0, 41.3, "DrugB"),
        (3.0, 42.1, "DrugB"),
        (4.0, 43.9, "DrugB"),
        (5.0, 44.7, "DrugB"),
        (6.0, 46.0, "DrugB"),
        (7.0, 47.4, "DrugB"),
        (8.0, 48.2, "DrugB"),
    ]
    .into_iter()
    .enumerate()
    {
        a_edits.push(json!({ "row": r, "col": 0, "value": cov }));
        a_edits.push(json!({ "row": r, "col": 1, "value": y }));
        a_edits.push(json!({ "row": r, "col": 2, "value": g }));
    }
    ok_cmd(&mut sa, "table.setCells", json!({ "sheet_id": "d", "edits": a_edits }));
    ok_cmd(
        &mut sa,
        "stats.run",
        json!({
            "sheet_id": "anc-mv",
            "source_sheet_id": "d",
            "kind": "ancova",
            "response_column": 1,
            "group_column": 2,
            "covariate_columns": [0],
            "multiplicity": "dunnett",
            "control_column": 0
        }),
    );
    ok_cmd(
        &mut sa,
        "stats.run",
        json!({
            "sheet_id": "mc-anc",
            "source_sheet_id": "d",
            "kind": "monte_carlo",
            "seed": 7,
            "iterations": 60,
            "downstream_result_sheet_id": "anc-mv",
            "tracked_scalars": [{ "label": "Group F", "parameter_key": "Group F" }]
        }),
    );
    let failed_anc = rs(&sa, "mc-anc").lookup_scalar("FailedIterations", None).expect("FailedIterations scalar");
    assert!(failed_anc > 0.0, "F43(b): MV Ancova MC must fail bootstrap draws missing pinned control `Vehicle`, got FailedIterations={failed_anc}");

    // (c) MV FactorialAnova with Dunnett control_factor = 0, control_column = 0 (`Vehicle`, rare):
    // draws where `Vehicle` drops out MUST fail instead of promoting `DrugA` to control 0.
    let mut sf = table("multiple_variables", &["Treatment", "Sex", "Y"], 18, 1);
    let mut f_edits = Vec::new();
    for (r, (tr, sex, y)) in [
        ("Vehicle", "F", 10.0),
        ("Vehicle", "M", 11.0),
        ("DrugA", "F", 20.0),
        ("DrugA", "F", 21.0),
        ("DrugA", "F", 22.0),
        ("DrugA", "F", 23.0),
        ("DrugA", "M", 24.0),
        ("DrugA", "M", 25.0),
        ("DrugA", "M", 26.0),
        ("DrugA", "M", 27.0),
        ("DrugB", "F", 40.0),
        ("DrugB", "F", 41.0),
        ("DrugB", "F", 42.0),
        ("DrugB", "F", 43.0),
        ("DrugB", "M", 44.0),
        ("DrugB", "M", 45.0),
        ("DrugB", "M", 46.0),
        ("DrugB", "M", 47.0),
    ]
    .into_iter()
    .enumerate()
    {
        f_edits.push(json!({ "row": r, "col": 0, "value": tr }));
        f_edits.push(json!({ "row": r, "col": 1, "value": sex }));
        f_edits.push(json!({ "row": r, "col": 2, "value": y }));
    }
    ok_cmd(&mut sf, "table.setCells", json!({ "sheet_id": "d", "edits": f_edits }));
    let mut fac_spec = curvebook_doc::FactorialAnovaSpec {
        multifactor_columns: vec![0, 1],
        response_column: Some(2),
        control_factor: Some(0),
        multiplicity: MultiplicitySpec { method: MultiplicityMethod::Dunnett { control_column: 0 }, ..MultiplicitySpec::default() },
        ..curvebook_doc::FactorialAnovaSpec::default()
    };
    fac_spec.three_way = false;
    let fac_analysis = AnalysisSpec::new("fac-mv", "d", AnalysisKind::FactorialAnova(fac_spec)).unwrap();
    ok_cmd(&mut sf, "analysis.run", json!({ "spec": fac_analysis, "allow_failed": true }));
    assert_eq!(rs(&sf, "fac-mv").status, ResultStatus::UpToDate);
    ok_cmd(
        &mut sf,
        "stats.run",
        json!({
            "sheet_id": "mc-fac",
            "source_sheet_id": "d",
            "kind": "monte_carlo",
            "seed": 7,
            "iterations": 60,
            "downstream_result_sheet_id": "fac-mv",
            "tracked_scalars": [{ "label": "MS residual", "parameter_key": "MS residual" }]
        }),
    );
    let failed_fac = rs(&sf, "mc-fac").lookup_scalar("FailedIterations", None).expect("FailedIterations scalar");
    assert!(
        failed_fac > 0.0,
        "F43(c): MV FactorialAnova MC must fail bootstrap draws missing pinned control `Vehicle`, got FailedIterations={failed_fac}"
    );
}

/// F48: `table.sortRows` and `table.reverseRows` must pin `GraphSpec::multivariate`
/// `x_level_order_override` and `ColorChannelMapping::Categorical::level_order_override` when set
/// to `LevelOrderKind::EntryOrder` so plotted categories & color mapping never reorder.
#[test]
fn f48_sort_and_reverse_rows_pin_mv_graph_level_order_overrides() {
    let mk = || {
        let mut s = table("multiple_variables", &["Group", "Color", "Y"], 6, 1);
        let rows = [
            ("Ctrl", "Red", 1.0),
            ("Ctrl", "Red", 2.0),
            ("Drug", "Blue", 10.0),
            ("Drug", "Blue", 11.0),
            ("High", "Green", 30.0),
            ("High", "Green", 31.0),
        ];
        let mut edits = Vec::new();
        for (r, (g, col, y)) in rows.into_iter().enumerate() {
            edits.push(json!({ "row": r, "col": 0, "value": g }));
            edits.push(json!({ "row": r, "col": 1, "value": col }));
            edits.push(json!({ "row": r, "col": 2, "value": y }));
        }
        ok_cmd(&mut s, "table.setCells", json!({ "sheet_id": "d", "edits": edits }));
        ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "g", "data_sheet_id": "d", "kind": "multiple_variables" }));
        {
            let mut doc = s.document().clone();
            let gs = doc.graph_sheet_mut(&SheetId::new("g")).unwrap();
            let mv = gs.spec.multivariate.as_mut().expect("MV graph encoding");
            mv.x_column = 0;
            mv.y_column = 2;
            mv.x_level_order_override = Some(LevelOrderSpec { order: LevelOrderKind::EntryOrder, reversed: false });
            mv.color = curvebook_doc::ColorChannelMapping::Categorical {
                column: 1,
                palette: curvebook_palette::PaletteId::OkabeIto,
                level_order_override: Some(LevelOrderSpec { order: LevelOrderKind::EntryOrder, reversed: false }),
            };
            s = Session::from_document(doc);
        }
        s
    };

    let check_pinned = |s: &Session, op: &str| {
        let mv = s.document().graph_sheet(&SheetId::new("g")).unwrap().spec.multivariate.as_ref().unwrap();
        assert_eq!(
            mv.x_level_order_override.as_ref().map(|o| &o.order),
            Some(&LevelOrderKind::Explicit(vec![String::from("Ctrl"), String::from("Drug"), String::from("High")])),
            "F48 ({op}): x_level_order_override must be pinned from EntryOrder to Explicit([Ctrl, Drug, High])"
        );
        match &mv.color {
            curvebook_doc::ColorChannelMapping::Categorical { level_order_override, .. } => {
                assert_eq!(
                    level_order_override.as_ref().map(|o| &o.order),
                    Some(&LevelOrderKind::Explicit(vec![String::from("Red"), String::from("Blue"), String::from("Green")])),
                    "F48 ({op}): categorical color level_order_override must be pinned from EntryOrder to Explicit([Red, Blue, Green])"
                );
            }
            other => panic!("expected Categorical color channel, got {other:?}"),
        }
    };

    let mut s_rev = mk();
    ok_cmd(&mut s_rev, "table.reverseRows", json!({ "sheet_id": "d" }));
    check_pinned(&s_rev, "reverseRows");

    let mut s_sort = mk();
    ok_cmd(&mut s_sort, "table.sortRows", json!({ "sheet_id": "d", "by": "column", "col": 2, "direction": "desc" }));
    check_pinned(&s_sort, "sortRows");
}

/// F49: Grouped row deletion remaps row-factor `ComparisonBracket`s with `cells: None`, and
/// XY `BlandAltman::xy_y_column` poisoned by `table.deleteColumns` stays poisoned even after
/// inserting a replacement column at the same index.
#[test]
fn f49_grouped_row_delete_remaps_row_factor_brackets_and_bland_altman_stays_poisoned() {
    // (a) Grouped row delete remaps ComparisonBracket { cells: None, group_a: 1, group_b: 2 } -> (0, 1).
    let mut sg = table("grouped", &["Alfa", "Bravo"], 3, 2);
    ok_cmd(&mut sg, "table.setRowTitles", json!({ "sheet_id": "d", "titles": ["R0", "R1", "R2"] }));
    fill(&mut sg, 3, 2, 2, |r, c, k| json!(value(r, c, k)));
    ok_cmd(
        &mut sg,
        "stats.run",
        json!({ "sheet_id": "tw", "source_sheet_id": "d", "kind": "two_way_anova", "all_pairs_factor": 0, "multiplicity": "tukey" }),
    );
    ok_cmd(&mut sg, "graph.create", json!({ "sheet_id": "g", "data_sheet_id": "d", "kind": "grouped" }));
    {
        let mut doc = sg.document().clone();
        let gs = doc.graph_sheet_mut(&SheetId::new("g")).unwrap();
        gs.spec.comparisons.push(PairwiseBracketSpec {
            result_sheet_id: SheetId::new("tw"),
            group_a: 1,
            group_b: 2,
            style: BracketStyle::Square,
            label_mode: BracketLabelMode::NumericPOrQ,
            hide_if_non_significant: false,
            stroke_width_pt: 0.75,
            font_size_pt: 8.0,
            bracket_step_pt: None,
            cells: None,
        });
        sg = Session::from_document(doc);
    }
    ok_cmd(&mut sg, "table.deleteRows", json!({ "sheet_id": "d", "rows": [0] }));
    let b = &sg.document().graph_sheet(&SheetId::new("g")).unwrap().spec.comparisons[0];
    assert_eq!(
        (b.group_a, b.group_b),
        (0, 1),
        "F49(a): deleting row 0 on Grouped table must remap row-factor ComparisonBracket(cells: None) (1, 2) -> (0, 1)"
    );

    // (b) XY BlandAltman xy_y_column poisoned by deleteColumns stays Failed after insertColumn at the same index.
    let mut sx = table("xy", &["Alfa", "Bravo"], 6, 1);
    ok_cmd(&mut sx, "table.setXCells", json!({ "sheet_id": "d", "start_row": 0, "values": [1, 2, 3, 4, 5, 6] }));
    fill(&mut sx, 6, 2, 1, |r, c, _| json!(value(r, c, 0) + (r + 1) as f64));
    let ba_spec = AnalysisSpec::new(
        "ba-xy",
        "d",
        AnalysisKind::BlandAltman(curvebook_doc::BlandAltmanSpec {
            xy_compare_x_vs_y: Some(true),
            xy_y_column: Some(1),
            ..curvebook_doc::BlandAltmanSpec::default()
        }),
    )
    .unwrap();
    ok_cmd(&mut sx, "analysis.run", json!({ "spec": ba_spec, "allow_failed": true }));
    assert_eq!(rs(&sx, "ba-xy").status, ResultStatus::UpToDate);
    ok_cmd(&mut sx, "table.deleteColumns", json!({ "sheet_id": "d", "col": 1 }));
    assert!(matches!(rs(&sx, "ba-xy").status, ResultStatus::Failed { .. }));
    // Insert a brand-new column at index 1 and fill it: BlandAltman MUST stay Failed (non-revivable sentinel)!
    ok_cmd(&mut sx, "table.insertColumn", json!({ "sheet_id": "d", "at_col": 1, "title": "Stranger" }));
    let fill_new: Vec<Value> = (0..6).map(|r| json!({ "row": r, "col": 1, "value": 50.0 + r as f64 })).collect();
    ok_cmd(&mut sx, "table.setCells", json!({ "sheet_id": "d", "edits": fill_new }));
    assert!(
        matches!(rs(&sx, "ba-xy").status, ResultStatus::Failed { .. }),
        "F49(b): poisoned BlandAltman xy_y_column must NOT revive to UpToDate when a new column is inserted at index 1, got {:?}",
        rs(&sx, "ba-xy").status
    );
}

/// F50: `sheet.applyPipeline` on a `Transform` (`Math log10`) with a `LayoutItem::LiveTable`
/// targeting its summary tab must NOT corrupt `selected_cols`/`selected_rows` when target columns
/// and rows reorder.
#[test]
fn f50_apply_pipeline_preserves_transform_summary_tab_live_table_selection() {
    let mut s = Session::new();
    ok_cmd(
        &mut s,
        "table.importCsv",
        json!({
            "sheet_id": "d1",
            "archetype": "column",
            "has_row_titles": true,
            "csv": "Row,Alfa,Bravo\nR0,10,50\nR1,12,52\nR2,14,54\n"
        }),
    );
    ok_cmd(&mut s, "transform.run", json!({ "sheet_id": "log1", "source_sheet_id": "d1", "kind": "math", "y_transform": "log10" }));
    let sum_tab_id = rs(&s, "log1").tabs[0].id.clone();
    ok_cmd(&mut s, "layout.create", json!({ "sheet_id": "lay1", "title": "Summary Layout" }));
    ok_cmd(
        &mut s,
        "edit.pasteResultTable",
        json!({
            "source_sheet_id": "log1",
            "tab_id": sum_tab_id,
            "target_sheet_id": "lay1",
            "panel_id": "lt-summary",
            "selected_rows": [0],
            "selected_cols": [0]
        }),
    );

    ok_cmd(
        &mut s,
        "table.importCsv",
        json!({
            "sheet_id": "d2",
            "archetype": "column",
            "has_row_titles": true,
            "csv": "Row,Bravo,Alfa\nR2,54,14\nR1,52,12\nR0,50,10\n"
        }),
    );
    let out = ok_cmd(&mut s, "sheet.applyPipeline", json!({ "donor_sheet_id": "d1", "sheet_id": "d2", "apply_layouts": true }));
    let lay_id = out.payload["layout_sheet_ids"][0].as_str().unwrap();
    let cloned_lay = s.document().layout_sheet(&SheetId::new(lay_id)).unwrap();
    let (sel_rows, sel_cols) = cloned_lay
        .spec
        .items
        .iter()
        .find_map(|item| match item {
            LayoutItem::LiveTable { selected_rows, selected_cols, .. } => Some((selected_rows.clone(), selected_cols.clone())),
            _ => None,
        })
        .expect("cloned LiveTable item");
    assert_eq!(sel_cols.as_deref(), Some(&[0][..]), "F50: applyPipeline must not remap Transform summary-tab LiveTable selected_cols");
    assert_eq!(sel_rows.as_deref(), Some(&[0][..]), "F50: applyPipeline must not remap Transform summary-tab LiveTable selected_rows");
}

/// F52: Grouped `table.deleteRows` must divide flat cell indices by `selected_data_sets.len()`
/// on subsetted 2-way `FactorialAnova` brackets (`cells: None`) and must NOT let `Standard`-mode
/// simple-effect indices (`idx >= old_rows`) collide with marginal row indices.
#[test]
fn f52_grouped_row_delete_subsetted_and_standard_simple_effect_brackets() {
    // (a) Subsetted 3-row x 4-col Grouped 2-way FactorialAnova (`selected_data_sets: [0, 2]`, n_cols = 2):
    // cell (R1, C0) = 1*2+0 = 2 and (R2, C0) = 2*2+0 = 4 must remap to (0, 2) on deleteRows([0]).
    let mut s_sub = table("grouped", &["C0", "C1", "C2", "C3"], 3, 2);
    ok_cmd(&mut s_sub, "table.setRowTitles", json!({ "sheet_id": "d", "titles": ["R0", "R1", "R2"] }));
    fill(&mut s_sub, 3, 4, 2, |r, c, k| json!(value(r, c, k)));
    ok_cmd(
        &mut s_sub,
        "stats.run",
        json!({
            "sheet_id": "tw-sub",
            "source_sheet_id": "d",
            "kind": "two_way_anova",
            "selected_data_sets": [0, 2],
            "multiplicity": "tukey",
            "comparison_family_mode": "two_factor_families"
        }),
    );
    ok_cmd(&mut s_sub, "graph.create", json!({ "sheet_id": "g", "data_sheet_id": "d", "kind": "grouped" }));
    {
        let mut doc = s_sub.document().clone();
        // Freeze and clear comparison_cells/pairwise_comparisons so `cells: None` stays unset
        // across `Session::from_document` and directly exercises `map_grouped_bracket_group_for_row_edit`.
        let tw = doc.result_sheet_mut(&SheetId::new("tw-sub")).unwrap();
        tw.frozen = true;
        tw.comparison_cells.clear();
        tw.pairwise_comparisons.clear();
        let gs = doc.graph_sheet_mut(&SheetId::new("g")).unwrap();
        gs.spec.comparisons.push(PairwiseBracketSpec {
            result_sheet_id: SheetId::new("tw-sub"),
            group_a: 2,
            group_b: 4,
            style: BracketStyle::Square,
            label_mode: BracketLabelMode::NumericPOrQ,
            hide_if_non_significant: false,
            stroke_width_pt: 0.75,
            font_size_pt: 8.0,
            bracket_step_pt: None,
            cells: None,
        });
        s_sub = Session::from_document(doc);
    }
    assert!(s_sub.document().graph_sheet(&SheetId::new("g")).unwrap().spec.comparisons[0].cells.is_none());
    ok_cmd(&mut s_sub, "table.deleteRows", json!({ "sheet_id": "d", "rows": [0] }));
    let comps = &s_sub.document().graph_sheet(&SheetId::new("g")).unwrap().spec.comparisons;
    assert_eq!(comps.len(), 1, "F52(a): surviving subsetted bracket (2, 4) must not be dropped on deleteRows([0])");
    assert_eq!((comps[0].group_a, comps[0].group_b), (0, 2), "F52(a): subsetted 2-way bracket (2, 4) must remap to (0, 2)");

    // (b) Standard-mode simple-effect bracket (`idx >= old_rows == 3`) must not collide with row marginal indices 0..2.
    let mut s_std = table("grouped", &["Alfa", "Bravo"], 3, 2);
    ok_cmd(&mut s_std, "table.setRowTitles", json!({ "sheet_id": "d", "titles": ["R0", "R1", "R2"] }));
    fill(&mut s_std, 3, 2, 2, |r, c, k| json!(value(r, c, k)));
    ok_cmd(
        &mut s_std,
        "stats.run",
        json!({ "sheet_id": "tw-std", "source_sheet_id": "d", "kind": "two_way_anova", "all_pairs_factor": 0, "multiplicity": "tukey" }),
    );
    ok_cmd(&mut s_std, "graph.create", json!({ "sheet_id": "g", "data_sheet_id": "d", "kind": "grouped" }));
    {
        let mut doc = s_std.document().clone();
        let tw = doc.result_sheet_mut(&SheetId::new("tw-std")).unwrap();
        tw.frozen = true;
        tw.comparison_cells.clear();
        tw.pairwise_comparisons.clear();
        let gs = doc.graph_sheet_mut(&SheetId::new("g")).unwrap();
        gs.spec.comparisons.push(PairwiseBracketSpec {
            result_sheet_id: SheetId::new("tw-std"),
            group_a: 3,
            group_b: 5,
            style: BracketStyle::Square,
            label_mode: BracketLabelMode::NumericPOrQ,
            hide_if_non_significant: false,
            stroke_width_pt: 0.75,
            font_size_pt: 8.0,
            bracket_step_pt: None,
            cells: None,
        });
        s_std = Session::from_document(doc);
    }
    assert!(s_std.document().graph_sheet(&SheetId::new("g")).unwrap().spec.comparisons[0].cells.is_none());
    ok_cmd(&mut s_std, "table.deleteRows", json!({ "sheet_id": "d", "rows": [0] }));
    let std_comps = &s_std.document().graph_sheet(&SheetId::new("g")).unwrap().spec.comparisons;
    assert!(
        std_comps.iter().all(|b| b.group_a != 2 && b.group_b != 2),
        "F52(b): Standard-mode simple-effect bracket (3, 5) must not collide with marginal index 2 after deleteRows([0]), got {std_comps:?}"
    );
}

/// F53: `table.convertArchetype` must NOT leave stale `ComparisonBracket`s on `XY -> Column`
/// (while keeping incompatible `fit` `Failed` with empty `fitted_curves` per Option B / `session_invariant_fuzzer`),
/// AND must remap or drop `ModelEquation`s on `Grouped(rep >= 2) -> Column` (`Expanded`).
#[test]
fn f53_convert_archetype_xy_to_column_does_not_leave_stale_brackets_or_equations() {
    // (a) XY -> Column: incompatible `anc` and `fit` must fail with empty live comparisons/curves
    // (preserving bracket round-trip semantics on incompatible conversions per session_invariant_fuzzer).
    let mut s = table("xy", &["Alfa", "Bravo"], 6, 1);
    ok_cmd(&mut s, "table.setXCells", json!({ "sheet_id": "d", "start_row": 0, "values": [1, 2, 3, 4, 5, 6] }));
    fill(&mut s, 6, 2, 1, |r, c, _| json!(value(r, c, 0) + (r + 1) as f64 * (c + 1) as f64));
    ok_cmd(&mut s, "fit.run", json!({ "sheet_id": "fit", "source_sheet_id": "d", "kind": "straight_line" }));
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "anc", "source_sheet_id": "d", "kind": "ancova", "multiplicity": "tukey" }));
    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "g", "data_sheet_id": "d", "kind": "xy" }));
    {
        let mut doc = s.document().clone();
        let gs = doc.graph_sheet_mut(&SheetId::new("g")).unwrap();
        gs.spec.comparisons.push(PairwiseBracketSpec {
            result_sheet_id: SheetId::new("anc"),
            group_a: 0,
            group_b: 1,
            style: BracketStyle::Square,
            label_mode: BracketLabelMode::NumericPOrQ,
            hide_if_non_significant: false,
            stroke_width_pt: 0.75,
            font_size_pt: 8.0,
            bracket_step_pt: None,
            cells: None,
        });
        gs.spec.annotations.push(GraphAnnotation::ModelEquation {
            result_sheet_id: SheetId::new("fit"),
            data_set_index: 1,
            mode: EquationDisplayMode::Substituted,
            bounds_pt: RectPt::new(10.0, 10.0, 120.0, 24.0),
            font_size_pt: 9.0,
            bordered: false,
        });
        s = Session::from_document(doc);
    }

    ok_cmd(&mut s, "table.convertArchetype", json!({ "sheet_id": "d", "target_kind": "Column", "allow_lossy": true }));
    assert!(
        matches!(rs(&s, "anc").status, ResultStatus::Failed { .. }) && rs(&s, "anc").pairwise_comparisons.is_empty(),
        "F53(a): incompatible Ancova on XY -> Column must fail with empty live comparisons, got {:?}",
        rs(&s, "anc").status
    );
    assert!(matches!(rs(&s, "fit").status, ResultStatus::Failed { .. }) && rs(&s, "fit").fitted_curves.is_empty());

    // (b) Grouped(replicates: 2) -> Column (`Expanded`): compatible `OneWayAnova` ComparisonBracket
    // (0, 1) must be dropped on `Expanded` (never left stale at (0, 1) = Alfa rep 1 vs Alfa rep 2!),
    // AND `ModelEquation` referencing col 1 (`Bravo`) must be remapped to 2 or dropped.
    let mut sg = table("grouped", &["Alfa", "Bravo", "Charlie"], 6, 2);
    ok_cmd(&mut sg, "table.setRowTitles", json!({ "sheet_id": "d", "titles": ["1", "2", "3", "4", "5", "6"] }));
    fill(&mut sg, 6, 3, 2, |r, c, k| json!(value(r, c, k) + (r + 1) as f64 * (c + 1) as f64));
    ok_cmd(&mut sg, "stats.run", json!({ "sheet_id": "gow", "source_sheet_id": "d", "kind": "rm_one_way_anova", "multiplicity": "bonferroni" }));
    ok_cmd(&mut sg, "fit.run", json!({ "sheet_id": "gfit", "source_sheet_id": "d", "kind": "straight_line" }));
    ok_cmd(&mut sg, "graph.create", json!({ "sheet_id": "gg", "data_sheet_id": "d", "kind": "grouped" }));
    {
        let mut doc = sg.document().clone();
        let gs = doc.graph_sheet_mut(&SheetId::new("gg")).unwrap();
        gs.spec.comparisons.push(PairwiseBracketSpec {
            result_sheet_id: SheetId::new("gow"),
            group_a: 0,
            group_b: 1,
            style: BracketStyle::Square,
            label_mode: BracketLabelMode::NumericPOrQ,
            hide_if_non_significant: false,
            stroke_width_pt: 0.75,
            font_size_pt: 8.0,
            bracket_step_pt: None,
            cells: None,
        });
        gs.spec.annotations.push(GraphAnnotation::ModelEquation {
            result_sheet_id: SheetId::new("gfit"),
            data_set_index: 1,
            mode: EquationDisplayMode::Substituted,
            bounds_pt: RectPt::new(10.0, 10.0, 120.0, 24.0),
            font_size_pt: 9.0,
            bordered: false,
        });
        sg = Session::from_document(doc);
    }
    ok_cmd(&mut sg, "table.convertArchetype", json!({ "sheet_id": "d", "target_kind": "Column", "allow_lossy": true }));
    let gg = sg.document().graph_sheet(&SheetId::new("gg")).unwrap();
    assert!(
        gg.spec.comparisons.is_empty(),
        "F53(b): Grouped(rep=2) -> Column must drop compatible OneWayAnova ComparisonBracket on Expanded, got {:?}",
        gg.spec.comparisons
    );
    let g_eq_idx = gg.spec.annotations.iter().find_map(|a| match a {
        GraphAnnotation::ModelEquation { data_set_index, .. } => Some(*data_set_index),
        _ => None,
    });
    assert!(
        g_eq_idx.is_none() || g_eq_idx == Some(2),
        "F53(b): Grouped(rep=2) -> Column left stale ModelEquation at index {g_eq_idx:?} (Alfa rep 2!) instead of None or Some(2)"
    );
}

/// F54: Appending or inserting a 2nd Y column onto a 1-col `Xy` table must keep default
/// `BlandAltman` (`xy_compare_x_vs_y: None`, comparing `MethodA vs MethodB`) pinned to `Some(true)`,
/// never flipping silently to `MethodB vs MethodC`.
#[test]
fn f54_append_or_insert_second_xy_column_keeps_default_bland_altman_x_vs_y() {
    let mk = || {
        let mut s = table("xy", &["MethodB"], 6, 1);
        ok_cmd(&mut s, "table.setXCells", json!({ "sheet_id": "d", "start_row": 0, "values": [10, 20, 30, 40, 50, 60] }));
        fill(&mut s, 6, 1, 1, |r, _, _| json!(11.0 + r as f64 * 10.0 + (r % 2) as f64 * 0.5));
        // Construct a loaded 1-col XY BlandAltman spec with `xy_compare_x_vs_y: None`
        // (legacy/default serde state before appending a 2nd Y column).
        ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "ba", "source_sheet_id": "d", "kind": "bland_altman" }));
        let before = result_facts(s.document(), rs(&s, "ba"));
        let mut doc = s.document().clone();
        if let AnalysisKind::BlandAltman(ba) = &mut doc.result_sheet_mut(&SheetId::new("ba")).unwrap().analysis.kind {
            ba.xy_compare_x_vs_y = None;
        }
        s = Session::from_document(doc);
        assert!(matches!(&rs(&s, "ba").analysis.kind, AnalysisKind::BlandAltman(ba) if ba.xy_compare_x_vs_y.is_none()));
        (s, before)
    };

    // (a) table.insertColumn at end (col 1 = MethodC)
    let (mut s_ins, before_ins) = mk();
    ok_cmd(&mut s_ins, "table.insertColumn", json!({ "sheet_id": "d", "at_col": 1, "title": "MethodC" }));
    let fill_c: Vec<Value> = (0..6).map(|r| json!({ "row": r, "col": 1, "value": 200.0 + r as f64 })).collect();
    ok_cmd(&mut s_ins, "table.setCells", json!({ "sheet_id": "d", "edits": fill_c }));
    assert!(
        matches!(&rs(&s_ins, "ba").analysis.kind, AnalysisKind::BlandAltman(ba) if ba.xy_compare_x_vs_y == Some(true)),
        "F54(a): inserting 2nd XY col must pin BlandAltman xy_compare_x_vs_y = Some(true), got {:?}",
        rs(&s_ins, "ba").analysis.kind
    );
    assert_eq!(
        difference(&before_ins, &result_facts(s_ins.document(), rs(&s_ins, "ba"))),
        None,
        "F54(a): BlandAltman flipped away from X vs MethodB"
    );

    // (b) table.paste append_columns (MethodC)
    let (mut s_paste, before_paste) = mk();
    ok_cmd(&mut s_paste, "table.paste", json!({ "sheet_id": "d", "mode": "append_columns", "rows": [[200], [201], [202], [203], [204], [205]] }));
    assert!(
        matches!(&rs(&s_paste, "ba").analysis.kind, AnalysisKind::BlandAltman(ba) if ba.xy_compare_x_vs_y == Some(true)),
        "F54(b): paste append_columns on 1-col XY must pin BlandAltman xy_compare_x_vs_y = Some(true), got {:?}",
        rs(&s_paste, "ba").analysis.kind
    );
    assert_eq!(
        difference(&before_paste, &result_facts(s_paste.document(), rs(&s_paste, "ba"))),
        None,
        "F54(b): BlandAltman flipped away from X vs MethodB on paste append_columns"
    );
}
