//! Stateful model-based `Session::execute` project-invariant fuzzer (`R28.13`).
//!
//! Guards the P1 stateful-session cluster (`CB-001`, `CB-007`, `CB-009`, `CB-028`, `CB-032`,
//! `CB-034`, `CB-038`, `CB-048`, `CB-050`, `CB-059`, `CB-063`, `CB-155`, `CB-157`–`CB-159`,
//! `CB-166`, `CB-180`).

use crate::prelude::*;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;

use curvebook_format::save_project_bytes;
use proptest::collection::vec;
use proptest::prelude::TestCaseError;
use proptest::strategy::{BoxedStrategy, Strategy};
use proptest::{prop_assert, prop_assert_eq, proptest};

// ---------------------------------------------------------------------------
// Workspace & Fixture Setup
// ---------------------------------------------------------------------------

struct FuzzerWorkspace {
    _root: TempDir,
    dir_a: PathBuf,
    dir_b: PathBuf,
    ext_csv_a: PathBuf,
    proj_a: PathBuf,
    proj_b: PathBuf,
    export_dir: PathBuf,
    merge_donor_b64: String,
}

impl FuzzerWorkspace {
    fn new() -> Result<Self, String> {
        let root = TempDir::try_new("r28-13-fuzz")?;
        let dir_a = root.child("workdir_a");
        let dir_b = root.child("workdir_b");
        let export_dir = dir_a.join("exports");
        fs::create_dir_all(&export_dir).map_err(|e| format!("create dir_a/exports: {e}"))?;
        fs::create_dir_all(&dir_b).map_err(|e| format!("create dir_b: {e}"))?;

        let ext_csv_a = dir_a.join("ext_data.csv");
        let ext_csv_b = dir_b.join("ext_data.csv");
        fs::write(&ext_csv_a, "10.0,20.0\n12.0,22.0\n").map_err(|e| format!("write ext_data.csv in dir_a: {e}"))?;
        // Decoy file with identical basename in dir_b to detect silent relative-link rebinding (CB-157).
        fs::write(&ext_csv_b, "9999.0,8888.0\n7777.0,6666.0\n").map_err(|e| format!("write decoy ext_data.csv in dir_b: {e}"))?;

        let donor_bytes = build_merge_donor_bytes()?;
        let merge_donor_b64 = encode_base64(&donor_bytes);
        let proj_a = dir_a.join("session.curvebook");
        let proj_b = dir_b.join("session.curvebook");

        Ok(Self { _root: root, dir_a, dir_b, ext_csv_a, proj_a, proj_b, export_dir, merge_donor_b64 })
    }
}

fn build_merge_donor_bytes() -> Result<Vec<u8>, String> {
    let mut doc = ProjectDocument::new("Merge Donor").map_err(|e| e.to_string())?;
    doc.add_data_sheet(col_sheet("donor-col", "Donor Groups", &[("Ctrl", &[5.0, 6.0, 7.0, 8.0]), ("Treated", &[15.0, 16.0, 17.0, 18.0])]))
        .map_err(|e| e.to_string())?;
    let mut s = Session::from_document(doc);
    s.execute("stats.run", json!({ "sheet_id": "donor-res", "source_sheet_id": "donor-col", "kind": "unpaired_t" })).map_err(|e| e.to_string())?;
    s.execute("graph.create", json!({ "sheet_id": "donor-gr", "data_sheet_id": "donor-col", "kind": "column" })).map_err(|e| e.to_string())?;
    save_project_bytes(s.document()).map_err(|e| e.to_string())
}

fn seed_invariant_session(ws: &FuzzerWorkspace) -> Result<Session, String> {
    let mut doc = ProjectDocument::new("R28.13 Invariant Fixture").map_err(|e| e.to_string())?;
    for sheet in [
        col_sheet(
            "col-src",
            "Source Groups",
            &[("A", &[10.0, 12.0, 14.0, 16.0, 18.0]), ("B", &[20.0, 22.0, 24.0, 26.0, 28.0]), ("C", &[30.0, 32.0, 34.0, 36.0, 38.0])],
        ),
        col_sheet(
            "col-alt",
            "Alternate Groups",
            &[
                ("X1", &[100.0, 102.0, 104.0, 106.0, 108.0]),
                ("X2", &[110.0, 112.0, 114.0, 116.0, 118.0]),
                ("X3", &[120.0, 122.0, 124.0, 126.0, 128.0]),
            ],
        ),
        col_sheet(
            "col-linked",
            "Internal Linked",
            &[("L1", &[0.0, 0.0, 0.0, 0.0, 777.0, 0.0]), ("L2", &[0.0, 0.0, 0.0, 0.0, 0.0, 0.0]), ("Manual", &[888.0, 0.0, 0.0, 0.0, 0.0, 999.0])],
        ),
        col_sheet("col-ext", "External Linked", &[("E1", &[0.0, 0.0, 0.0, 666.0]), ("E2", &[0.0, 0.0, 0.0, 0.0]), ("Keep", &[555.0, 0.0, 0.0, 0.0])]),
        xy_sheet(
            "xy-1",
            "Dose Response",
            "Dose",
            &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0],
            &[("Y1", &[2.0, 4.1, 5.9, 8.2, 10.1, 12.0]), ("Y2", &[3.0, 6.0, 9.1, 11.9, 15.2, 18.0])],
        ),
        mv_sheet(
            "mv-1",
            "Multivariate Formulas",
            &[],
            &[
                ("Cohort", Some(VariableRole::Categorical), &[Cell::text("Low"), Cell::text("High"), Cell::text("Low"), Cell::text("High")]),
                ("Score", Some(VariableRole::Continuous), &[Cell::number(10.0), Cell::number(20.0), Cell::number(30.0), Cell::number(40.0)]),
                ("Bonus", Some(VariableRole::Continuous), &[Cell::number(1.0), Cell::number(2.0), Cell::number(3.0), Cell::number(4.0)]),
                ("Total", Some(VariableRole::Continuous), &[Cell::empty(), Cell::empty(), Cell::empty(), Cell::empty()]),
            ],
        ),
    ] {
        doc.add_data_sheet(sheet).map_err(|e| e.to_string())?;
    }

    let policy = ExternalPathPolicy::workdir(&ws.dir_a).map_err(|e| e.to_string())?;
    let mut s = Session::from_document(doc).with_path_policy(policy);

    let setup_cmds: Vec<(&str, Value)> = vec![
        ("table.setDisplayDecimals", json!({ "sheet_id": "xy-1", "col": 0, "decimals": 2 })),
        ("table.excludeCells", json!({ "sheet_id": "xy-1", "cells": [{ "row": 5, "col": 1 }], "excluded": true })),
        (
            "table.pasteLink",
            json!({
                "target_sheet_id": "col-linked",
                "source_sheet_id": "col-src",
                "source_range": { "start": { "row": 0, "col": 0 }, "end": { "row": 2, "col": 0 } },
                "start_row": 0,
                "start_col": 0
            }),
        ),
        (
            "table.importCsv",
            json!({
                "sheet_id": "col-ext",
                "path": ws.ext_csv_a.to_string_lossy(),
                "delimiter": ",",
                "has_header": false,
                "replace": false,
                "link": true,
                "start_row": 0,
                "start_col": 0
            }),
        ),
        ("table.setCalculatedVariable", json!({ "sheet_id": "mv-1", "col": 3, "title": "Total", "formula": "= [Score] * 2 + [Bonus]" })),
        ("transform.run", json!({ "sheet_id": "res-xform", "source_sheet_id": "xy-1", "kind": "normalize" })),
        ("stats.run", json!({ "sheet_id": "res-anova", "source_sheet_id": "col-src", "kind": "one_way_anova" })),
        (
            "stats.run",
            json!({
                "sheet_id": "res-boot",
                "source_sheet_id": "col-src",
                "kind": "unpaired_t",
                "bootstrap_ci": { "resamples": 200, "seed": 42 }
            }),
        ),
        ("fit.run", json!({ "sheet_id": "res-fit", "source_sheet_id": "xy-1", "kind": "linear_regression" })),
        ("graph.create", json!({ "sheet_id": "gr-col", "data_sheet_id": "col-src", "kind": "column" })),
        ("graph.addComparisonBrackets", json!({ "sheet_id": "gr-col", "result_sheet_id": "res-anova", "significant_only": false })),
        (
            "graph.addAnnotation",
            json!({
                "sheet_id": "gr-col",
                "annotation": {
                    "EmbeddedResultTable": {
                        "result_sheet_id": "res-anova",
                        "tab_id": null,
                        "bounds_pt": { "x": 10.0, "y": 10.0, "width": 120.0, "height": 60.0 }
                    }
                }
            }),
        ),
        ("graph.create", json!({ "sheet_id": "gr-xy", "data_sheet_id": "xy-1", "kind": "xy" })),
        ("graph.setRegressionOverlay", json!({ "sheet_id": "gr-xy", "series_index": 0, "result_sheet_id": "res-fit", "data_set_index": 0 })),
        (
            "graph.addAnnotation",
            json!({
                "sheet_id": "gr-xy",
                "annotation": {
                    "ModelEquation": {
                        "result_sheet_id": "res-fit",
                        "data_set_index": 0,
                        "mode": "Substituted",
                        "bounds_pt": { "x": 15.0, "y": 15.0, "width": 140.0, "height": 30.0 }
                    }
                }
            }),
        ),
        ("layout.create", json!({ "sheet_id": "lay-1", "preset": "double_column", "grid_template": [2, 1] })),
        ("layout.addPanel", json!({ "sheet_id": "lay-1", "kind": "graph", "graph_sheet_id": "gr-col", "bounds_pt": [10.0, 10.0, 200.0, 150.0] })),
        (
            "layout.addPanel",
            json!({ "sheet_id": "lay-1", "kind": "table", "source_sheet_id": "res-anova", "bounds_pt": [220.0, 10.0, 180.0, 150.0] }),
        ),
    ];

    for (cmd_id, params) in setup_cmds {
        s.execute(cmd_id, params).map_err(|e| format!("fixture setup `{cmd_id}` failed: {e}"))?;
    }
    Ok(s)
}

// ---------------------------------------------------------------------------
// Project-Wide Invariant Model & Checker
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
struct GraphBindingSnapshot {
    primary_source_sheet_id: SheetId,
    series_sources: Vec<(SheetId, usize)>,
    bracket_results: Vec<SheetId>,
    cld_result: Option<SheetId>,
    embedded_tables: Vec<(SheetId, Option<String>)>,
    fit_cards: Vec<(SheetId, usize)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct LayoutBindingSnapshot {
    live_tables: Vec<(String, SheetId, Option<String>)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct FormulaBindingSnapshot {
    /// `(sheet_id, col_idx) -> (column_title, formula_text)`
    formulas: BTreeMap<(SheetId, usize), (String, String)>,
}

#[derive(Debug, Clone)]
struct InvariantModel {
    /// Manual sentinel cells outside any link's footprint: `(sheet_id, coord) -> expected Cell`.
    manual_sentinels: BTreeMap<(SheetId, CellCoord), Cell>,
    graph_bindings: BTreeMap<SheetId, GraphBindingSnapshot>,
    layout_bindings: BTreeMap<SheetId, LayoutBindingSnapshot>,
    formula_bindings: FormulaBindingSnapshot,
}

impl InvariantModel {
    fn capture_from(doc: &ProjectDocument) -> Self {
        let mut manual_sentinels = BTreeMap::new();
        for (sid, coord) in [
            ("col-linked", CellCoord::new(4, 0, 0)),
            ("col-linked", CellCoord::new(0, 2, 0)),
            ("col-linked", CellCoord::new(5, 2, 0)),
            ("col-ext", CellCoord::new(3, 0, 0)),
            ("col-ext", CellCoord::new(0, 2, 0)),
        ] {
            let sheet_id = SheetId::new(sid);
            if let Some(ds) = doc.data_sheet(&sheet_id)
                && let Some(cell) = ds.cell(coord)
                && !ds.linked_regions.iter().any(|r| r.owns_coord(coord))
            {
                manual_sentinels.insert((sheet_id, coord), cell.clone());
            }
        }
        Self {
            manual_sentinels,
            graph_bindings: snapshot_graph_bindings(doc),
            layout_bindings: snapshot_layout_bindings(doc),
            formula_bindings: snapshot_formula_bindings(doc),
        }
    }

    fn refresh_snapshots(&mut self, doc: &ProjectDocument) {
        self.graph_bindings = snapshot_graph_bindings(doc);
        self.layout_bindings = snapshot_layout_bindings(doc);
        self.formula_bindings = snapshot_formula_bindings(doc);
    }
}

fn snapshot_graph_bindings(doc: &ProjectDocument) -> BTreeMap<SheetId, GraphBindingSnapshot> {
    let mut out = BTreeMap::new();
    for gs in &doc.graph_sheets {
        let series_sources = gs.spec.series.iter().map(|s| (s.source_sheet_id.clone(), s.data_set_index)).collect();
        let bracket_results = gs.spec.comparisons.iter().map(|b| b.result_sheet_id.clone()).collect();
        let cld_result = gs.spec.compact_letter_display.as_ref().map(|c| c.result_sheet_id.clone());
        let mut embedded_tables = Vec::new();
        let mut fit_cards = Vec::new();
        for ann in &gs.spec.annotations {
            match ann {
                GraphAnnotation::EmbeddedResultTable { result_sheet_id, tab_id, .. } => {
                    embedded_tables.push((result_sheet_id.clone(), tab_id.clone()));
                }
                GraphAnnotation::ModelEquation { result_sheet_id, data_set_index, .. } => {
                    fit_cards.push((result_sheet_id.clone(), *data_set_index));
                }
                _ => {}
            }
        }
        out.insert(
            gs.id.clone(),
            GraphBindingSnapshot {
                primary_source_sheet_id: gs.spec.primary_source_sheet_id.clone(),
                series_sources,
                bracket_results,
                cld_result,
                embedded_tables,
                fit_cards,
            },
        );
    }
    out
}

fn snapshot_layout_bindings(doc: &ProjectDocument) -> BTreeMap<SheetId, LayoutBindingSnapshot> {
    let mut out = BTreeMap::new();
    for ls in &doc.layout_sheets {
        let mut live_tables = Vec::new();
        for item in &ls.spec.items {
            if let LayoutItem::LiveTable { id, source_sheet_id, tab_id, .. } = item {
                live_tables.push((id.clone(), source_sheet_id.clone(), tab_id.clone()));
            }
        }
        out.insert(ls.id.clone(), LayoutBindingSnapshot { live_tables });
    }
    out
}

fn snapshot_formula_bindings(doc: &ProjectDocument) -> FormulaBindingSnapshot {
    let mut formulas = BTreeMap::new();
    for ds in &doc.data_sheets {
        if let TableArchetype::MultipleVariables(mv) = &ds.archetype {
            for (idx, var) in mv.variables.iter().enumerate() {
                if let VariableSource::Calculated { formula, .. } = &var.source {
                    formulas.insert((ds.id.clone(), idx), (var.title.clone(), formula.clone()));
                }
            }
        }
    }
    FormulaBindingSnapshot { formulas }
}

fn collect_all_cells_flat(ds: &DataSheet) -> Vec<(CellValue, bool)> {
    let mut cells = Vec::new();
    let rows = ds.archetype.row_count();
    // Include X/Time column cells for Xy and Survival tables, and numeric row spacing for Grouped tables.
    if matches!(ds.archetype, TableArchetype::Xy(_) | TableArchetype::Survival(_)) {
        for r in 0..rows {
            if let Some(cell) = ds.x_or_time_cell(r, 0)
                && (!matches!(cell.value, CellValue::Empty) || cell.excluded)
            {
                cells.push((cell.value.clone(), cell.excluded));
            }
        }
    } else if let TableArchetype::Grouped(g) = &ds.archetype
        && let Some(spacing) = &g.row_numeric_spacing
    {
        for &v in spacing.iter().flatten() {
            cells.push((CellValue::Number(v), false));
        }
    }
    let cols = ds.archetype.column_count();
    for c in 0..cols {
        for r in 0..rows {
            // Collect subcol 0 (and any additional subcols when present).
            let mut s = 0usize;
            while let Some(cell) = ds.cell(CellCoord::new(r, c, s)) {
                if !matches!(cell.value, CellValue::Empty) || cell.excluded {
                    cells.push((cell.value.clone(), cell.excluded));
                }
                s += 1;
            }
        }
    }
    cells
}

fn collect_display_decimals(ds: &DataSheet) -> Vec<Option<u8>> {
    match &ds.archetype {
        TableArchetype::Xy(t) => {
            let mut out = Vec::with_capacity(1 + t.data_sets.len());
            out.push(t.x_display_decimals);
            out.extend(t.data_sets.iter().map(|c| c.display_decimals));
            out
        }
        TableArchetype::Column(t) => t.data_sets.iter().map(|c| c.display_decimals).collect(),
        TableArchetype::Grouped(t) => t.data_sets.iter().map(|c| c.display_decimals).collect(),
        TableArchetype::Contingency(t) => t.data_sets.iter().map(|c| c.display_decimals).collect(),
        TableArchetype::Survival(t) => t.cohorts.iter().map(|c| c.display_decimals).collect(),
        TableArchetype::PartsOfWhole(t) => t.data_sets.iter().map(|c| c.display_decimals).collect(),
        TableArchetype::MultipleVariables(t) => t.variables.iter().map(|v| v.display_decimals).collect(),
        TableArchetype::Nested(_) => Vec::new(),
    }
}

/// Core project-wide structural and semantic invariants checked after EVERY command.
fn check_project_wide_invariants(doc: &ProjectDocument, context: &str) -> Result<(), String> {
    // 1. Document structural validation.
    doc.validate().map_err(|e| format!("[{context}] ProjectDocument::validate() failed: {e}"))?;

    // 2. No `Failed` sheet retains cached bootstrap distributions or result outputs (CB-159).
    for rs in &doc.result_sheets {
        if matches!(rs.status, ResultStatus::Failed { .. }) {
            if !rs.bootstrap_distributions.is_empty() {
                return Err(format!("[{context}] Failed result `{}` retained {} bootstrap_distributions", rs.id, rs.bootstrap_distributions.len()));
            }
            if !rs.tabs.is_empty() {
                return Err(format!("[{context}] Failed result `{}` retained {} tabs", rs.id, rs.tabs.len()));
            }
            if !rs.scalars.is_empty() {
                return Err(format!("[{context}] Failed result `{}` retained {} scalars", rs.id, rs.scalars.len()));
            }
            if !rs.pairwise_comparisons.is_empty() {
                return Err(format!("[{context}] Failed result `{}` retained {} pairwise_comparisons", rs.id, rs.pairwise_comparisons.len()));
            }
            if !rs.fitted_curves.is_empty() {
                return Err(format!("[{context}] Failed result `{}` retained {} fitted_curves", rs.id, rs.fitted_curves.len()));
            }
            if rs.analyzable_data.is_some() {
                return Err(format!("[{context}] Failed result `{}` retained analyzable_data", rs.id));
            }
            if !rs.eliminated_outliers.is_empty() {
                return Err(format!("[{context}] Failed result `{}` retained eliminated_outliers", rs.id));
            }
            if rs.observation_accounting.is_some() {
                return Err(format!("[{context}] Failed result `{}` retained observation_accounting", rs.id));
            }
            if rs.p_value_method.is_some() {
                return Err(format!("[{context}] Failed result `{}` retained p_value_method", rs.id));
            }
        }
    }

    // 3. No `UpToDate` sheet depends (directly or transitively across non-frozen sheets) on a
    //    `Dirty`, `Failed`, or `ImportedStale` upstream sheet (CB-034, CB-050, CB-059).
    for rs in &doc.result_sheets {
        if rs.status == ResultStatus::UpToDate {
            let mut visited = BTreeSet::new();
            check_no_unhealthy_upstream(doc, rs, &mut visited, context)?;
        }
    }

    Ok(())
}

fn check_no_unhealthy_upstream(doc: &ProjectDocument, rs: &ResultSheet, visited: &mut BTreeSet<SheetId>, context: &str) -> Result<(), String> {
    let mut stack: Vec<SheetId> = rs.analysis.source_sheet_id.iter().cloned().collect();
    while let Some(up_id) = stack.pop() {
        if !visited.insert(up_id.clone()) {
            continue;
        }
        if let Some(up_rs) = doc.result_sheet(&up_id) {
            if up_rs.frozen {
                // Frozen result sheets intentionally hold their cached snapshot.
                continue;
            }
            match &up_rs.status {
                ResultStatus::UpToDate | ResultStatus::FrozenStale => {
                    if let Some(next_id) = &up_rs.analysis.source_sheet_id {
                        stack.push(next_id.clone());
                    }
                }
                ResultStatus::Dirty | ResultStatus::Failed { .. } | ResultStatus::ImportedStale | ResultStatus::Imported => {
                    return Err(format!(
                        "[{context}] UpToDate result `{}` depends on non-UpToDate upstream result `{}` ({:?})",
                        rs.id, up_rs.id, up_rs.status
                    ));
                }
            }
        } else if let Some(up_ds) = doc.data_sheet(&up_id) {
            if up_ds.frozen {
                // Frozen data sheets intentionally hold their cached snapshot.
                continue;
            }
            for region in &up_ds.linked_regions {
                if let LinkSource::InternalSheet { sheet_id, .. } = &region.spec.source {
                    stack.push(sheet_id.clone());
                }
            }
        }
    }
    Ok(())
}

/// Check transition invariants between `before` and `after` for a successful command.
#[allow(clippy::too_many_arguments)]
fn check_transition_invariants(
    cmd: &str,
    params: &Value,
    before_session: &Session,
    after_session: &Session,
    outcome: &CommandOutcome,
    model: &mut InvariantModel,
    context: &str,
) -> Result<(), String> {
    let before_doc = before_session.document();
    let after_doc = after_session.document();

    // A. Non-native saves/exports must preserve dirty state and native file_path (CB-009, CB-089).
    let is_non_native_export = matches!(
        cmd,
        "project.saveTemplate"
            | "project.exportPzfx"
            | "project.exportPrism"
            | "table.exportCsv"
            | "analysis.exportCsv"
            | "analysis.exportJson"
            | "graph.exportSvg"
            | "graph.exportPng"
            | "graph.exportPdf"
            | "graph.exportEmf"
    );
    if is_non_native_export {
        if after_session.is_dirty() != before_session.is_dirty() {
            return Err(format!(
                "[{context}] non-native `{cmd}` altered session dirty state ({} -> {})",
                before_session.is_dirty(),
                after_session.is_dirty()
            ));
        }
        if after_session.file_path() != before_session.file_path() {
            return Err(format!(
                "[{context}] non-native `{cmd}` altered session file_path ({:?} -> {:?})",
                before_session.file_path(),
                after_session.file_path()
            ));
        }
        if outcome.mutated || after_doc != before_doc {
            return Err(format!("[{context}] non-native `{cmd}` unexpectedly mutated ProjectDocument"));
        }
    }

    // B. Manual cells outside every active link's exact written footprint remain untouched
    //    across link creation, link refresh, and upstream edits (CB-028, CB-048, CB-063, CB-155).
    check_manual_sentinels_after_command(cmd, params, before_doc, after_doc, model, context)?;

    // C. Formulas, graph series, brackets, fit cards, and live tables never silently rebind
    //    (CB-032, CB-155, CB-158, CB-061, CB-062).
    check_no_silent_rebinding(cmd, params, before_doc, after_doc, model, context)?;

    // D. Lossless archetype conversion preserves values, exclusions, links, and formatting (CB-063, CB-166).
    if cmd == "table.convertArchetype"
        && let Some(sid) = params.get("sheet_id").and_then(Value::as_str)
        && outcome.payload.get("preview").and_then(|p| p.get("lossy")).and_then(Value::as_bool) == Some(false)
    {
        let sheet_id = SheetId::new(sid);
        if let (Some(old_ds), Some(new_ds)) = (before_doc.data_sheet(&sheet_id), after_doc.data_sheet(&sheet_id)) {
            check_lossless_conversion_preserved(old_ds, new_ds, context)?;
        }
    }

    model.refresh_snapshots(after_doc);
    Ok(())
}

fn check_manual_sentinels_after_command(
    cmd: &str,
    params: &Value,
    before_doc: &ProjectDocument,
    after_doc: &ProjectDocument,
    model: &mut InvariantModel,
    context: &str,
) -> Result<(), String> {
    // Commands that directly edit/paste/clear/convert/sort a specific sheet can legitimately update
    // or shift sentinels on THAT target sheet; sentinels on all OTHER sheets (and on any sheet
    // refreshed via `project.recalculate` or upstream link refresh) MUST remain untouched.
    let direct_target_sheet: Option<SheetId> = match cmd {
        "table.setCell"
        | "table.setCells"
        | "table.clearCells"
        | "table.excludeCells"
        | "table.paste"
        | "table.sortRows"
        | "table.convertArchetype"
        | "table.setDisplayDecimals" => params.get("sheet_id").and_then(Value::as_str).map(SheetId::new),
        _ => None,
    };

    let mut updated_sentinels = BTreeMap::new();
    for ((sid, coord), expected_cell) in &model.manual_sentinels {
        let Some(after_ds) = after_doc.data_sheet(sid) else {
            continue;
        };
        if after_ds.linked_regions.iter().any(|r| r.owns_coord(*coord)) {
            // If a link explicitly now owns this coordinate (e.g., direct pasteLink onto it),
            // stop tracking it as a manual sentinel.
            continue;
        }

        if direct_target_sheet.as_ref() == Some(sid) {
            // Direct edit on this sheet: update sentinel to its new value if still present.
            if let Some(new_cell) = after_ds.cell(*coord) {
                updated_sentinels.insert((sid.clone(), *coord), new_cell.clone());
            }
            continue;
        }

        // For link refreshes (`project.recalculate`, `table.pasteLink`, `table.importCsv`, upstream
        // edits, retargets, merges, saves): manual cells outside every link's footprint MUST be untouched.
        let actual_cell = after_ds.cell(*coord);
        if actual_cell != Some(expected_cell) {
            let before_cell = before_doc.data_sheet(sid).and_then(|d| d.cell(*coord));
            return Err(format!(
                "[{context}] manual cell ({sid}, {coord:?}) outside link footprint changed by `{cmd}`: before={before_cell:?}, expected={expected_cell:?}, actual={actual_cell:?}"
            ));
        }
        updated_sentinels.insert((sid.clone(), *coord), expected_cell.clone());
    }
    model.manual_sentinels = updated_sentinels;
    Ok(())
}

fn check_no_silent_rebinding(
    cmd: &str,
    params: &Value,
    before_doc: &ProjectDocument,
    after_doc: &ProjectDocument,
    model: &InvariantModel,
    context: &str,
) -> Result<(), String> {
    // 1. Graph series, brackets, CLD, embedded live tables, and fit cards must not silently rebind.
    let new_graphs = snapshot_graph_bindings(after_doc);
    for (gid, old_snap) in &model.graph_bindings {
        let Some(new_snap) = new_graphs.get(gid) else {
            continue;
        };
        if new_snap.primary_source_sheet_id != old_snap.primary_source_sheet_id {
            return Err(format!(
                "[{context}] graph `{gid}` primary_source_sheet_id silently rebound on `{cmd}`: `{}` -> `{}`",
                old_snap.primary_source_sheet_id, new_snap.primary_source_sheet_id
            ));
        }
        if new_snap.bracket_results != old_snap.bracket_results {
            return Err(format!(
                "[{context}] graph `{gid}` comparison brackets silently rebound on `{cmd}`: {:?} -> {:?}",
                old_snap.bracket_results, new_snap.bracket_results
            ));
        }
        if new_snap.cld_result != old_snap.cld_result {
            return Err(format!("[{context}] graph `{gid}` CLD silently rebound on `{cmd}`: {:?} -> {:?}", old_snap.cld_result, new_snap.cld_result));
        }
        if new_snap.embedded_tables != old_snap.embedded_tables {
            return Err(format!(
                "[{context}] graph `{gid}` EmbeddedResultTable silently rebound on `{cmd}`: {:?} -> {:?}",
                old_snap.embedded_tables, new_snap.embedded_tables
            ));
        }
        if new_snap.fit_cards != old_snap.fit_cards {
            return Err(format!(
                "[{context}] graph `{gid}` ModelEquation fit card silently rebound on `{cmd}`: {:?} -> {:?}",
                old_snap.fit_cards, new_snap.fit_cards
            ));
        }
        // Series may change column indices on `table.convertArchetype` for the graph's own source,
        // but must never silently rebind `source_sheet_id` to a different sheet.
        for (old_s, new_s) in old_snap.series_sources.iter().zip(new_snap.series_sources.iter()) {
            if old_s.0 != new_s.0 {
                return Err(format!("[{context}] graph `{gid}` series silently rebound source_sheet_id on `{cmd}`: `{}` -> `{}`", old_s.0, new_s.0));
            }
        }
    }

    // 2. Layout LiveTable bindings must never silently rebind.
    let new_layouts = snapshot_layout_bindings(after_doc);
    for (lid, old_lay) in &model.layout_bindings {
        let Some(new_lay) = new_layouts.get(lid) else {
            continue;
        };
        if new_lay.live_tables != old_lay.live_tables {
            return Err(format!(
                "[{context}] layout `{lid}` LiveTable silently rebound on `{cmd}`: {:?} -> {:?}",
                old_lay.live_tables, new_lay.live_tables
            ));
        }
    }

    // 3. Calculated variable formulas must never silently vanish or silently rebind to a different column (CB-032).
    let new_formulas = snapshot_formula_bindings(after_doc);
    for ((sid, col_idx), (old_title, old_formula)) in &model.formula_bindings.formulas {
        let Some(after_ds) = after_doc.data_sheet(sid) else {
            continue;
        };
        if !matches!(after_ds.archetype, TableArchetype::MultipleVariables(_)) {
            // Archetype was converted away from MultipleVariables (only allowed if lossy).
            continue;
        }
        let Some((_, new_formula)) = new_formulas.formulas.get(&(sid.clone(), *col_idx)) else {
            return Err(format!("[{context}] calculated variable `{old_title}` on `{sid}` col {col_idx} silently lost its formula on `{cmd}`"));
        };
        if cmd != "table.setTitles" && cmd != "table.setCalculatedVariable" && new_formula != old_formula {
            return Err(format!("[{context}] formula on `{sid}` col {col_idx} silently changed on `{cmd}`: `{old_formula}` -> `{new_formula}`"));
        }
        if cmd == "table.setTitles"
            && params.get("sheet_id").and_then(Value::as_str) == Some(sid.as_str())
            && let (Some(TableArchetype::MultipleVariables(old_mv)), TableArchetype::MultipleVariables(new_mv)) =
                (before_doc.data_sheet(sid).map(|d| &d.archetype), &after_ds.archetype)
        {
            // Every `[ColName]` reference in `old_formula` that pointed to column `k` in `old_mv`
            // must point to `new_mv.variables[k].title` in `new_formula`, not to some other column.
            for (k, old_var) in old_mv.variables.iter().enumerate() {
                let old_ref = format!("[{}]", old_var.title);
                if old_formula.contains(&old_ref)
                    && let Some(new_var) = new_mv.variables.get(k)
                {
                    let expected_ref = format!("[{}]", new_var.title);
                    if !new_formula.contains(&expected_ref) {
                        return Err(format!(
                            "[{context}] renaming `{}` -> `{}` on `{sid}` failed to rewrite formula `{old_formula}` to `{expected_ref}` (got `{new_formula}`)",
                            old_var.title, new_var.title
                        ));
                    }
                }
            }
        }
    }

    Ok(())
}

type FlatCells = Vec<(CellValue, bool)>;

/// Measured cells on both sides of a `MultipleVariables` -> `Grouped` pivot, without the factor columns.
///
/// `None` (so every cell is compared) unless each level of every factor survives as a row or data-set title.
fn stacked_to_grouped_measured_cells(old_ds: &DataSheet, new_ds: &DataSheet) -> Option<(FlatCells, FlatCells)> {
    let (TableArchetype::MultipleVariables(mv), TableArchetype::Grouped(g)) = (&old_ds.archetype, &new_ds.archetype) else {
        return None;
    };
    let occupied = |c: &&Cell| !matches!(c.value, CellValue::Empty) || c.excluded;
    let (factors, measured): (Vec<_>, Vec<_>) = mv.variables.iter().partition(|v| v.role == VariableRole::Categorical);
    if factors.is_empty() || measured.is_empty() {
        return None;
    }
    let level_kept = |c: &Cell| match &c.value {
        CellValue::Number(n) => g.row_numeric_spacing.iter().flatten().any(|v| *v == Some(*n)),
        CellValue::Text(t) => g.row_titles.iter().chain(g.data_sets.iter().map(|d| &d.title)).any(|title| title == t),
        _ => false,
    };
    if !factors.iter().flat_map(|v| v.cells.iter()).filter(occupied).all(|c| !c.excluded && level_kept(c)) {
        return None;
    }
    let old = measured.iter().flat_map(|v| v.cells.iter()).filter(occupied).map(|c| (c.value.clone(), c.excluded)).collect();
    let new = g.data_sets.iter().flat_map(|d| d.cells.iter().flatten()).filter(occupied).map(|c| (c.value.clone(), c.excluded)).collect();
    Some((old, new))
}

fn check_lossless_conversion_preserved(old_ds: &DataSheet, new_ds: &DataSheet, context: &str) -> Result<(), String> {
    // 1. Linked regions count must be preserved when conversion reports lossless.
    if new_ds.linked_regions.len() != old_ds.linked_regions.len() {
        return Err(format!(
            "[{context}] lossless conversion of `{}` dropped linked_regions ({} -> {})",
            old_ds.id,
            old_ds.linked_regions.len(),
            new_ds.linked_regions.len()
        ));
    }

    // 2. Every non-empty cell value & exclusion flag from `old_ds` must be preserved in `new_ds`
    //    (synthesized X/factor columns like `Grouped -> Xy` may add cells, never drop them).
    let old_cells = collect_all_cells_flat(old_ds);
    let new_cells = collect_all_cells_flat(new_ds);
    let old_excluded = old_cells.iter().filter(|(_, ex)| *ex).count();
    let new_excluded = new_cells.iter().filter(|(_, ex)| *ex).count();
    if old_excluded != new_excluded {
        return Err(format!("[{context}] lossless conversion of `{}` lost excluded cells ({old_excluded} -> {new_excluded})", old_ds.id));
    }
    // A stacked -> Grouped pivot repeats each factor level once per value, and the pivot keeps it once, as a title.
    let pivot = stacked_to_grouped_measured_cells(old_ds, new_ds);
    let (old_cells, new_cells) = pivot.unwrap_or((old_cells, new_cells));
    let mut new_multiset: BTreeMap<String, usize> = BTreeMap::new();
    for (val, ex) in &new_cells {
        *new_multiset.entry(format!("{val:?}:{ex}")).or_insert(0) += 1;
    }
    for (val, ex) in &old_cells {
        let key = format!("{val:?}:{ex}");
        match new_multiset.get_mut(&key) {
            Some(count) if *count > 0 => *count -= 1,
            _ => {
                return Err(format!("[{context}] lossless conversion of `{}` dropped or altered cell ({val:?}, excluded={ex})", old_ds.id));
            }
        }
    }

    // 3. Explicit display_decimals formatting must be preserved across mapped columns.
    let old_decs: Vec<u8> = collect_display_decimals(old_ds).into_iter().flatten().collect();
    let new_decs: Vec<u8> = collect_display_decimals(new_ds).into_iter().flatten().collect();
    if old_decs != new_decs {
        return Err(format!("[{context}] lossless conversion of `{}` altered display_decimals ({old_decs:?} -> {new_decs:?})", old_ds.id));
    }

    Ok(())
}

// ---------------------------------------------------------------------------
// Proptest Strategy: 5–15 Step Stateful Sequences
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
enum FuzzerStep {
    EditCell { sheet_idx: usize, row: usize, col: usize, val_mode: u8 },
    ClearColumnOrRow { sheet_idx: usize, col: usize, full_col: bool },
    ExcludeCell { sheet_idx: usize, row: usize, col: usize, excluded: bool },
    ClipboardPaste { sheet_idx: usize, row: usize, col: usize, placement_idx: usize },
    CsvImport { linked: bool, variant: u8 },
    PasteLink { src_idx: usize, dst_idx: usize, rows: usize, start_row: usize },
    ConvertArchetype { sheet_idx: usize, target_idx: usize, allow_lossy: bool },
    RenameColumn { sheet_idx: usize, rename_variant: u8 },
    AnalysisRetarget { res_idx: usize, target_idx: usize, allow_failed: bool },
    AnalysisUpdateParams { res_idx: usize, conf_idx: usize },
    LinkRefresh { ext_csv_variant: u8 },
    ProjectMerge,
    SaveAndReloadDifferentWorkdir,
    NonNativeExport { kind_idx: usize },
}

fn fuzzer_step_strategy() -> BoxedStrategy<FuzzerStep> {
    proptest::prop_oneof![
        3 => (0usize..5, 0usize..5, 0usize..3, 0u8..5).prop_map(|(sheet_idx, row, col, val_mode)| FuzzerStep::EditCell {
            sheet_idx, row, col, val_mode,
        }),
        2 => (0usize..4, 0usize..3, proptest::bool::ANY).prop_map(|(sheet_idx, col, full_col)| FuzzerStep::ClearColumnOrRow {
            sheet_idx, col, full_col,
        }),
        1 => (0usize..4, 0usize..4, 0usize..2, proptest::bool::ANY).prop_map(|(sheet_idx, row, col, excluded)| FuzzerStep::ExcludeCell {
            sheet_idx, row, col, excluded,
        }),
        2 => (0usize..4, 0usize..4, 0usize..3, 0usize..3).prop_map(|(sheet_idx, row, col, placement_idx)| FuzzerStep::ClipboardPaste {
            sheet_idx, row, col, placement_idx,
        }),
        2 => (proptest::bool::ANY, 0u8..4).prop_map(|(linked, variant)| FuzzerStep::CsvImport { linked, variant }),
        2 => (0usize..3, 0usize..2, 1usize..4, 0usize..3).prop_map(|(src_idx, dst_idx, rows, start_row)| FuzzerStep::PasteLink {
            src_idx, dst_idx, rows, start_row,
        }),
        2 => (0usize..3, 0usize..4, proptest::bool::ANY).prop_map(|(sheet_idx, target_idx, allow_lossy)| FuzzerStep::ConvertArchetype {
            sheet_idx, target_idx, allow_lossy,
        }),
        2 => (0usize..3, 0u8..4).prop_map(|(sheet_idx, rename_variant)| FuzzerStep::RenameColumn { sheet_idx, rename_variant }),
        2 => (0usize..3, 0usize..3, proptest::bool::ANY).prop_map(|(res_idx, target_idx, allow_failed)| FuzzerStep::AnalysisRetarget {
            res_idx, target_idx, allow_failed,
        }),
        1 => (0usize..3, 0usize..3).prop_map(|(res_idx, conf_idx)| FuzzerStep::AnalysisUpdateParams { res_idx, conf_idx }),
        2 => (0u8..5).prop_map(|ext_csv_variant| FuzzerStep::LinkRefresh { ext_csv_variant }),
        1 => proptest::strategy::Just(FuzzerStep::ProjectMerge),
        1 => proptest::strategy::Just(FuzzerStep::SaveAndReloadDifferentWorkdir),
        2 => (0usize..7).prop_map(|kind_idx| FuzzerStep::NonNativeExport { kind_idx }),
    ]
    .boxed()
}

fn mutate_external_csv(ws: &FuzzerWorkspace, variant: u8) -> Result<(), String> {
    let contents = match variant % 5 {
        0 => "11.0,21.0\n13.0,23.0\n",
        // Grow rows (exercises CB-028 expansion conflict against manual sentinel at row 3).
        1 => "11.0,21.0\n13.0,23.0\n15.0,25.0\n17.0,27.0\n",
        // Uneven / ragged rows (exercises CB-048).
        2 => "11.0,\n13.0,23.0\n",
        // Empty file (exercises CB-048 empty footprint).
        3 => "",
        // Shrink to 1 row.
        _ => "19.5,29.5\n",
    };
    fs::write(&ws.ext_csv_a, contents).map_err(|e| format!("mutate ext_data.csv: {e}"))
}

fn run_step(
    session: &mut Session,
    ws: &FuzzerWorkspace,
    model: &mut InvariantModel,
    step: &FuzzerStep,
    step_idx: usize,
) -> Result<(), TestCaseError> {
    let context = format!("step {step_idx} ({step:?})");

    // Special composite step: save in dir_a, copy to dir_b (with decoy ext_data.csv), reopen in dir_b!
    if matches!(step, FuzzerStep::SaveAndReloadDifferentWorkdir) {
        execute_and_check(session, "project.save", json!({ "path": ws.proj_a.to_string_lossy() }), model, &context)?;
        let saved_doc = session.document().clone();
        fs::copy(&ws.proj_a, &ws.proj_b).map_err(|e| TestCaseError::fail(format!("[{context}] copy archive to dir_b: {e}")))?;

        let policy_b = ExternalPathPolicy::workdir(&ws.dir_b).map_err(|e| TestCaseError::fail(e.to_string()))?;
        let mut reopened = Session::new().with_path_policy(policy_b);
        let open_res = reopened.execute("project.open", json!({ "path": ws.proj_b.to_string_lossy() }));
        prop_assert!(open_res.is_ok(), "[{context}] project.open in dir_b failed: {:?}", open_res.err());
        prop_assert!(!reopened.is_dirty(), "[{context}] freshly reopened project must not be dirty");
        prop_assert_eq!(reopened.document(), &saved_doc, "[{}] save/reload from dir_b altered ProjectDocument", context);
        check_project_wide_invariants(reopened.document(), &format!("{context} (reopened in dir_b)")).map_err(TestCaseError::fail)?;

        // Refreshing external links from dir_b must NEVER pull decoy 9999.0 from dir_b/ext_data.csv (CB-157).
        let _ = reopened.execute("project.recalculate", json!({ "include_external_links": true }));
        if let Some(ext_ds) = reopened.document().data_sheet(&SheetId::new("col-ext")) {
            let v0 = ext_ds.cell(CellCoord::new(0, 0, 0)).and_then(Cell::active_number);
            prop_assert!(
                v0 != Some(9999.0),
                "[{context}] CB-157 violation: reopening in dir_b silently rebound external link to decoy CSV (got {v0:?})"
            );
        }
        check_project_wide_invariants(reopened.document(), &format!("{context} (after dir_b recalc)")).map_err(TestCaseError::fail)?;
        return Ok(());
    }

    let (cmd, params) = match step {
        FuzzerStep::EditCell { sheet_idx, row, col, val_mode } => {
            let sid = ["col-src", "col-alt", "xy-1", "mv-1", "col-linked"][sheet_idx % 5];
            let val = match val_mode % 5 {
                0 => json!(15.5 + (*row as f64)),
                1 => json!(25.0 + (*col as f64) * 2.0),
                2 => json!(100.0 + (step_idx as f64)),
                3 => Value::Null,
                _ => json!("label_txt"),
            };
            ("table.setCell", json!({ "sheet_id": sid, "row": *row, "col": *col, "value": val }))
        }
        FuzzerStep::ClearColumnOrRow { sheet_idx, col, full_col } => {
            let sid = ["col-src", "col-alt", "xy-1", "col-linked"][sheet_idx % 4];
            if *full_col {
                ("table.clearCells", json!({ "sheet_id": sid, "row_start": 0, "row_end": 4, "col_start": *col, "col_end": *col }))
            } else {
                ("table.clearCells", json!({ "sheet_id": sid, "row_start": 0, "row_end": 0, "col_start": 0, "col_end": *col }))
            }
        }
        FuzzerStep::ExcludeCell { sheet_idx, row, col, excluded } => {
            let sid = ["col-src", "col-alt", "xy-1", "col-linked"][sheet_idx % 4];
            ("table.excludeCells", json!({ "sheet_id": sid, "cells": [{ "row": *row, "col": *col }], "excluded": *excluded }))
        }
        FuzzerStep::ClipboardPaste { sheet_idx, row, col, placement_idx } => {
            let sid = ["col-src", "col-alt", "col-linked", "xy-1"][sheet_idx % 4];
            let placement = ["overwrite", "insert_rows", "append_rows"][placement_idx % 3];
            (
                "table.paste",
                json!({
                    "sheet_id": sid,
                    "start_row": *row,
                    "start_col": *col,
                    "placement": placement,
                    "rows": [[31.0, 41.0], [32.0, 42.0]]
                }),
            )
        }
        FuzzerStep::CsvImport { linked, variant } => {
            if *linked {
                mutate_external_csv(ws, *variant).map_err(TestCaseError::fail)?;
                let sid = format!("csv-link-{step_idx}");
                // Create target sheet with a manual sentinel outside the link footprint first.
                execute_and_check(
                    session,
                    "sheet.createData",
                    json!({ "sheet_id": sid, "kind": "column", "cols": 3, "rows": 4 }),
                    model,
                    &format!("{context} (create csv-link target)"),
                )?;
                execute_and_check(
                    session,
                    "table.setCell",
                    json!({ "sheet_id": sid, "row": 0, "col": 2, "value": 444.0 }),
                    model,
                    &format!("{context} (seed csv-link sentinel)"),
                )?;
                model.manual_sentinels.insert((SheetId::new(&sid), CellCoord::new(0, 2, 0)), Cell::number(444.0));
                (
                    "table.importCsv",
                    json!({
                        "sheet_id": sid,
                        "path": ws.ext_csv_a.to_string_lossy(),
                        "delimiter": ",",
                        "has_header": false,
                        "replace": false,
                        "link": true,
                        "start_row": 0,
                        "start_col": 0
                    }),
                )
            } else {
                let csv = match variant % 3 {
                    0 => "G1,G2\n10,20\n12,24\n14,26\n",
                    1 => "G1,G2\n10*,20\n12,24*\n",
                    _ => "X,Y\n1,2\n2,4\n3,6\n",
                };
                (
                    "table.importCsv",
                    json!({
                        "sheet_id": format!("csv-imp-{step_idx}"),
                        "title": format!("CSV {step_idx}"),
                        "archetype": "column",
                        "csv": csv
                    }),
                )
            }
        }
        FuzzerStep::PasteLink { src_idx, dst_idx, rows, start_row } => {
            let src = ["col-src", "col-alt", "res-xform"][src_idx % 3];
            let dst = ["col-linked", "col-ext"][dst_idx % 2];
            (
                "table.pasteLink",
                json!({
                    "target_sheet_id": dst,
                    "source_sheet_id": src,
                    "source_range": { "start": { "row": 0, "col": 0 }, "end": { "row": *rows, "col": 0 } },
                    "start_row": *start_row,
                    "start_col": 1
                }),
            )
        }
        FuzzerStep::ConvertArchetype { sheet_idx, target_idx, allow_lossy } => {
            let sid = ["xy-1", "col-alt", "col-linked"][sheet_idx % 3];
            let target_kind = ["Column", "Grouped", "Xy", "MultipleVariables"][target_idx % 4];
            ("table.convertArchetype", json!({ "sheet_id": sid, "target_kind": target_kind, "allow_lossy": *allow_lossy }))
        }
        FuzzerStep::RenameColumn { sheet_idx, rename_variant } => {
            let sid = ["mv-1", "col-src", "xy-1"][sheet_idx % 3];
            let titles = match (sid, rename_variant % 4) {
                ("mv-1", 0) => json!(["Cohort", "ScoreRenamed", "Bonus", "Total"]),
                ("mv-1", 1) => json!(["Cohort", "Bonus", "Score", "Total"]), // swap names — must not silently rebind!
                ("mv-1", 2) => json!(["Cohort", "Score", "BonusRenamed", "Total"]),
                ("mv-1", _) => json!(["Cohort", "Score", "Score", "Total"]), // duplicate name — must reject or not rebind
                (_, 0) => json!(["Alpha", "Beta", "Gamma"]),
                (_, 1) => json!(["B", "A", "C"]),
                (_, _) => json!(["Col1", "Col2"]),
            };
            ("table.setTitles", json!({ "sheet_id": sid, "titles": titles }))
        }
        FuzzerStep::AnalysisRetarget { res_idx, target_idx, allow_failed } => {
            let rid = ["res-anova", "res-boot", "res-fit"][res_idx % 3];
            let target = ["col-src", "col-alt", "xy-1"][target_idx % 3];
            ("analysis.retargetData", json!({ "sheet_id": rid, "source_sheet_id": target, "allow_failed": *allow_failed }))
        }
        FuzzerStep::AnalysisUpdateParams { res_idx, conf_idx } => {
            let rid = ["res-anova", "res-boot", "res-fit"][res_idx % 3];
            let conf = [90.0, 95.0, 99.0][conf_idx % 3];
            ("analysis.updateParams", json!({ "sheet_id": rid, "confidence_percent": conf }))
        }
        FuzzerStep::LinkRefresh { ext_csv_variant } => {
            mutate_external_csv(ws, *ext_csv_variant).map_err(TestCaseError::fail)?;
            ("project.recalculate", json!({ "include_external_links": true }))
        }
        FuzzerStep::ProjectMerge => ("project.merge", json!({ "bytes_base64": ws.merge_donor_b64, "merged_at": "unix:1700000000" })),
        FuzzerStep::NonNativeExport { kind_idx } => match kind_idx % 7 {
            0 => ("project.saveTemplate", json!({ "path": ws.export_dir.join(format!("tpl-{step_idx}.cbtemplate")).to_string_lossy() })),
            1 => ("project.exportPzfx", json!({ "path": ws.export_dir.join(format!("exp-{step_idx}.pzfx")).to_string_lossy() })),
            2 => ("project.exportPrism", json!({ "path": ws.export_dir.join(format!("exp-{step_idx}.prism")).to_string_lossy() })),
            3 => ("table.exportCsv", json!({ "sheet_id": "col-src", "path": ws.export_dir.join(format!("tbl-{step_idx}.csv")).to_string_lossy() })),
            4 => (
                "analysis.exportCsv",
                json!({ "sheet_id": "res-anova", "path": ws.export_dir.join(format!("res-{step_idx}.csv")).to_string_lossy() }),
            ),
            5 => (
                "analysis.exportJson",
                json!({ "sheet_id": "res-anova", "path": ws.export_dir.join(format!("res-{step_idx}.json")).to_string_lossy() }),
            ),
            _ => ("graph.exportSvg", json!({ "sheet_id": "gr-col", "path": ws.export_dir.join(format!("gr-{step_idx}.svg")).to_string_lossy() })),
        },
        FuzzerStep::SaveAndReloadDifferentWorkdir => return Ok(()),
    };

    execute_and_check(session, cmd, params, model, &context)
}

fn execute_and_check(session: &mut Session, cmd: &str, params: Value, model: &mut InvariantModel, context: &str) -> Result<(), TestCaseError> {
    let before_session = session.clone();
    let res: Result<CommandOutcome, EngineError> = session.execute(cmd, params.clone());
    match res {
        Err(err) => {
            prop_assert!(!err.message().contains("recovered from internal panic"), "[{context}] `{cmd}` panicked internally: {}", err.message());
            prop_assert_eq!(session, &before_session, "[{}] failed `{}` mutated Session state (err: {})", context, cmd, err.message());
        }
        Ok(outcome) => {
            prop_assert_eq!(outcome.command_id.as_str(), cmd);
            check_project_wide_invariants(session.document(), context).map_err(TestCaseError::fail)?;
            check_transition_invariants(cmd, &params, &before_session, session, &outcome, model, context).map_err(TestCaseError::fail)?;
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Proptest Suite & Deterministic Invariant / Strict-Xfail Probes
// ---------------------------------------------------------------------------

proptest! {
    #![proptest_config(proptest::test_runner::Config::with_cases(64))]

    #[test]
    fn proptest_stateful_session_project_invariants(
        steps in vec(fuzzer_step_strategy(), 5..=15)
    ) {
        let ws = FuzzerWorkspace::new().map_err(TestCaseError::fail)?;
        let mut session = seed_invariant_session(&ws).map_err(TestCaseError::fail)?;
        let mut model = InvariantModel::capture_from(session.document());
        check_project_wide_invariants(session.document(), "initial fixture").map_err(TestCaseError::fail)?;

        for (idx, step) in steps.iter().enumerate() {
            run_step(&mut session, &ws, &mut model, step, idx)?;
        }
    }
}

#[test]
fn lossless_archetype_conversion_preserves_values_exclusions_links_and_display_decimals() {
    let ws = FuzzerWorkspace::new().expect("workspace");
    let mut session = seed_invariant_session(&ws).expect("fixture");
    let mut model = InvariantModel::capture_from(session.document());

    // `xy-1` has display_decimals=2 on Y1 and an excluded cell at (5, 1).
    // Converting Xy -> Column -> Xy with allow_lossy=false must report lossless and preserve
    // all values, exclusions, links, and display_decimals.
    execute_and_check(
        &mut session,
        "table.convertArchetype",
        json!({ "sheet_id": "xy-1", "target_kind": "Column", "allow_lossy": false }),
        &mut model,
        "Xy -> Column lossless",
    )
    .expect("Xy -> Column lossless");
    execute_and_check(
        &mut session,
        "table.convertArchetype",
        json!({ "sheet_id": "xy-1", "target_kind": "Xy", "allow_lossy": false }),
        &mut model,
        "Column -> Xy lossless",
    )
    .expect("Column -> Xy lossless");
    execute_and_check(
        &mut session,
        "table.convertArchetype",
        json!({ "sheet_id": "xy-1", "target_kind": "MultipleVariables", "allow_lossy": false }),
        &mut model,
        "Xy -> MultipleVariables lossless",
    )
    .expect("Xy -> MultipleVariables lossless");
}

#[test]
fn save_reload_different_workdir_preserves_invariants_and_blocks_decoy_rebind() {
    let ws = FuzzerWorkspace::new().expect("workspace");
    let mut session = seed_invariant_session(&ws).expect("fixture");
    let mut model = InvariantModel::capture_from(session.document());
    check_project_wide_invariants(session.document(), "initial").expect("initial invariants");

    // Mutate cell, run non-native export (must stay dirty), then save and reload in dir_b.
    let edit_step = FuzzerStep::EditCell { sheet_idx: 0, row: 0, col: 0, val_mode: 0 };
    run_step(&mut session, &ws, &mut model, &edit_step, 0).expect("edit step");
    assert!(session.is_dirty(), "session must be dirty after cell edit");

    let exp_step = FuzzerStep::NonNativeExport { kind_idx: 1 };
    run_step(&mut session, &ws, &mut model, &exp_step, 1).expect("pzfx export step");
    assert!(session.is_dirty(), "non-native .pzfx export must preserve dirty state");

    let reload_step = FuzzerStep::SaveAndReloadDifferentWorkdir;
    run_step(&mut session, &ws, &mut model, &reload_step, 2).expect("save/reload different workdir");
}

#[test]
fn cb180_non_native_export_refuses_to_overwrite_open_project_path() {
    // Promoted from strict xfail once R30.1 fixed CB-180:
    // `project.saveTemplate`, `project.exportPzfx`, `project.exportPrism`, and `table.exportCsv`
    // must refuse to overwrite the session's own open `.curvebook` file_path when passed
    // `path == file_path`, leaving the saved project archive intact on disk.
    let dir = TempDir::try_new("cb180-guard").expect("tempdir");
    let proj_path = dir.child("live.curvebook");
    let mut s = Session::from_document({
        let mut d = ProjectDocument::new("CB-180 Probe").expect("project");
        d.add_data_sheet(col_sheet("c1", "Data", &[("A", &[1.0, 2.0, 3.0]), ("B", &[4.0, 5.0, 6.0])])).expect("sheet");
        d
    });
    ok_cmd(&mut s, "project.save", json!({ "path": proj_path.to_string_lossy() }));
    let original_bytes = fs::read(&proj_path).expect("read saved project");

    for (cmd, params) in [
        ("project.saveTemplate", json!({ "path": proj_path.to_string_lossy() })),
        ("project.exportPzfx", json!({ "path": proj_path.to_string_lossy() })),
        ("project.exportPrism", json!({ "path": proj_path.to_string_lossy() })),
        ("table.exportCsv", json!({ "sheet_id": "c1", "path": proj_path.to_string_lossy() })),
    ] {
        let mut probe = Session::new();
        ok_cmd(&mut probe, "project.open", json!({ "path": proj_path.to_string_lossy() }));
        assert!(probe.execute(cmd, params).is_err(), "`{cmd}` must refuse to overwrite open project path `{}`", proj_path.display());
        assert_eq!(
            fs::read(&proj_path).expect("read project after refused export"),
            original_bytes,
            "`{cmd}` must leave `{}` untouched",
            proj_path.display()
        );
    }
}

#[test]
fn stacked_table_pivots_back_to_grouped_without_losing_values_or_factor_levels() {
    let ws = FuzzerWorkspace::new().expect("workspace");
    let mut session = seed_invariant_session(&ws).expect("fixture");
    let mut model = InvariantModel::capture_from(session.document());
    for (target, lossy) in [("Xy", true), ("Grouped", false), ("MultipleVariables", false), ("Grouped", false)] {
        let params = json!({ "sheet_id": "col-linked", "target_kind": target, "allow_lossy": lossy });
        execute_and_check(&mut session, "table.convertArchetype", params, &mut model, target).expect(target);
    }

    // The relaxed rule for factor columns must still notice a lost value or a lost level.
    let stacked = {
        let mut s = seed_invariant_session(&ws).expect("fixture");
        for target in ["Xy", "Grouped", "MultipleVariables"] {
            ok_cmd(&mut s, "table.convertArchetype", json!({ "sheet_id": "col-linked", "target_kind": target, "allow_lossy": true }));
        }
        s.document().data_sheet(&SheetId::new("col-linked")).expect("stacked").clone()
    };
    let grouped = session.document().data_sheet(&SheetId::new("col-linked")).expect("grouped").clone();
    check_lossless_conversion_preserved(&stacked, &grouped, "intact").expect("intact pivot");

    let mut lost_value = grouped.clone();
    if let TableArchetype::Grouped(g) = &mut lost_value.archetype {
        g.data_sets[1].cells[0][0] = Cell::empty();
    }
    check_lossless_conversion_preserved(&stacked, &lost_value, "lost value").expect_err("lost value 888");

    let mut lost_level = grouped;
    if let TableArchetype::Grouped(g) = &mut lost_level.archetype {
        g.row_numeric_spacing.as_mut().expect("numeric rows")[0] = None;
    }
    check_lossless_conversion_preserved(&stacked, &lost_level, "lost level").expect_err("lost level 10");
}
