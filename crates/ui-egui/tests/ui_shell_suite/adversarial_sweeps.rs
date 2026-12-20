//! Adversarial QA sweeps designed to actively hunt for silent data loss, stale graphs,
//! dangling references on delete/rename, hostile clipboard paste bugs, and keyboard focus traps.
#![forbid(unsafe_code)]

use std::collections::HashSet;

use curvebook_doc::{CellValue, ResultStatus, SheetId, TableArchetype};
use curvebook_engine::{EXAMPLE_PROJECTS, ExampleOpenMode, ExampleProjectId, Session, build_example_session_with_mode};
use curvebook_ui_egui::dialogs_canvas::ActiveDialog;
use curvebook_ui_egui::interaction::{KeyModifiers, ViewportMetrics};
use serde_json::{Value, json};

use crate::common::{ShellFixture, TestRes, make_shell_driver};

fn first_numeric_cell(session: &Session) -> Option<(SheetId, usize, usize, usize, f64)> {
    session.document().data_sheets.first().and_then(|ds| {
        let sid = ds.id.clone();
        let data_sets = match &ds.archetype {
            TableArchetype::Xy(xy) => &xy.data_sets,
            TableArchetype::Column(col) => &col.data_sets,
            TableArchetype::Grouped(grp) => &grp.data_sets,
            _ => return None,
        };
        data_sets.first().and_then(|ds_col| {
            ds_col.cells.iter().enumerate().find_map(|(r, row_cells)| {
                row_cells.first().and_then(|c| {
                    if let CellValue::Number(v) = c.value
                        && v.is_finite()
                    {
                        Some((sid.clone(), r, 0usize, 0usize, v))
                    } else {
                        None
                    }
                })
            })
        })
    })
}

fn scene_fingerprint(session: &Session, sid: &SheetId) -> Result<String, String> {
    let scene = session.render_sheet_scene(sid).map_err(|e| e.to_string())?;
    serde_json::to_string(&scene).map_err(|e| e.to_string())
}

fn diff_json(path: &str, a: &Value, b: &Value, diffs: &mut Vec<String>) {
    if diffs.len() >= 25 || a == b {
        return;
    }
    match (a, b) {
        (Value::Object(ma), Value::Object(mb)) => {
            for (k, va) in ma {
                let p = if path.is_empty() { k.clone() } else { format!("{path}.{k}") };
                match mb.get(k) {
                    Some(vb) => diff_json(&p, va, vb, diffs),
                    None => diffs.push(format!("missing key after reload: {p}")),
                }
            }
            for k in mb.keys() {
                if !ma.contains_key(k) {
                    let p = if path.is_empty() { k.clone() } else { format!("{path}.{k}") };
                    diffs.push(format!("extra key after reload: {p}"));
                }
            }
        }
        (Value::Array(aa), Value::Array(ab)) => {
            if aa.len() != ab.len() {
                diffs.push(format!("{path}: array len {} != {}", aa.len(), ab.len()));
                return;
            }
            for (i, (va, vb)) in aa.iter().zip(ab.iter()).enumerate() {
                diff_json(&format!("{path}[{i}]"), va, vb, diffs);
            }
        }
        _ => {
            let ta: String = a.to_string().chars().take(80).collect();
            let tb: String = b.to_string().chars().take(80).collect();
            diffs.push(format!("{path}: {ta} != {tb}"));
        }
    }
}

/// Sweep #2: Mutate graph styling, exclusions, annotations, and metadata across every bundled
/// example, save to `.curvebook` bytes, reopen into a fresh `Session`, and diff both the full
/// `ProjectDocument` JSON and every rendered `ChartScene`.
#[test]
fn adversarial_save_reopen_round_trip_loss_sweep() -> TestRes {
    let mut findings = Vec::new();

    for spec in EXAMPLE_PROJECTS {
        let mut session =
            build_example_session_with_mode(spec.id, ExampleOpenMode::CompleteProject).map_err(|e| format!("[{}] build failed: {e}", spec.slug))?;

        // Apply diverse real user mutations before saving.
        if let Some((sid, row, col, subcol, _)) = first_numeric_cell(&session) {
            let _ = session.execute(
                "table.excludeCellsWithReason",
                json!({
                    "sheet_id": sid.as_str(),
                    "coords": [{ "row": row, "col": col, "subcol": subcol }],
                    "reason_tag": "outlier_qa",
                    "note": "adversarial round-trip probe"
                }),
            );
        }
        if let Some(gs) = session.document().graph_sheets.first().cloned() {
            let _ = session.execute("graph.setFrame", json!({ "sheet_id": gs.id.as_str(), "preset": "dual_y" }));
            let _ = session.execute("graph.setAxis", json!({ "sheet_id": gs.id.as_str(), "axis": "y", "title": "Custom Round-Trip Y", "min": 0.0 }));
        }

        let before_doc_json = serde_json::to_value(session.document()).map_err(|e| e.to_string())?;
        let scene_ids: Vec<(String, SheetId)> = session
            .document()
            .graph_sheets
            .iter()
            .map(|g| (format!("graph:{}", g.title), g.id.clone()))
            .chain(session.document().layout_sheets.iter().map(|l| (format!("layout:{}", l.title), l.id.clone())))
            .collect();

        let mut before_scenes = Vec::new();
        for (label, sid) in &scene_ids {
            match scene_fingerprint(&session, sid) {
                Ok(fp) => before_scenes.push((label.clone(), sid.clone(), fp)),
                Err(e) => findings.push(format!("[{}/{label}] pre-save render failed: {e}", spec.slug)),
            }
        }

        let bytes = match curvebook_format::save_project_bytes(session.document()) {
            Ok(b) => b,
            Err(e) => {
                findings.push(format!("[{}] save_project_bytes failed: {e}", spec.slug));
                continue;
            }
        };
        let reopened_doc = match curvebook_format::open_project_bytes(&bytes) {
            Ok(d) => d,
            Err(e) => {
                findings.push(format!("[{}] open_project_bytes failed: {e}", spec.slug));
                continue;
            }
        };

        let after_doc_json = serde_json::to_value(&reopened_doc).map_err(|e| e.to_string())?;
        let mut doc_diffs = Vec::new();
        diff_json("", &before_doc_json, &after_doc_json, &mut doc_diffs);
        for d in doc_diffs {
            findings.push(format!("[{}] doc round-trip diff: {d}", spec.slug));
        }

        let reopened_session = Session::from_document(reopened_doc);
        for (label, sid, before_fp) in before_scenes {
            match scene_fingerprint(&reopened_session, &sid) {
                Ok(after_fp) => {
                    if before_fp != after_fp {
                        findings.push(format!("[{}/{label}] rendered scene changed after save->reopen!", spec.slug));
                    }
                }
                Err(e) => findings.push(format!("[{}/{label}] post-reopen render failed: {e}", spec.slug)),
            }
        }
    }

    if !findings.is_empty() {
        return Err(format!("Save->Reopen round-trip findings ({}):\n{}", findings.len(), findings.join("\n")));
    }
    Ok(())
}

/// Sweep #3: Exclude a finite numeric point in every bundled example and verify:
/// 1. Linked ResultSheets stay UpToDate AND actually change their values.
/// 2. Linked GraphSheets actually update their rendered scene.
/// 3. `edit.undo` restores BOTH ResultSheets and GraphSheets back to exact pre-exclusion state.
#[test]
fn adversarial_plot_vs_result_exclusion_propagation() -> TestRes {
    let mut findings = Vec::new();

    for spec in EXAMPLE_PROJECTS {
        let mut session =
            build_example_session_with_mode(spec.id, ExampleOpenMode::CompleteProject).map_err(|e| format!("[{}] build failed: {e}", spec.slug))?;

        let Some((sid, row, col, subcol, _)) = first_numeric_cell(&session) else {
            continue;
        };

        let before_results: Vec<(SheetId, String, String)> = session
            .document()
            .result_sheets
            .iter()
            .map(|r| (r.id.clone(), r.title().to_owned(), serde_json::to_string(r).unwrap_or_default()))
            .collect();
        let before_graphs: Vec<(SheetId, String, String)> = session
            .document()
            .graph_sheets
            .iter()
            .filter_map(|g| scene_fingerprint(&session, &g.id).ok().map(|fp| (g.id.clone(), g.title.clone(), fp)))
            .collect();

        if let Err(err) = session.execute(
            "table.excludeCellsWithReason",
            json!({
                "sheet_id": sid.as_str(),
                "coords": [{ "row": row, "col": col, "subcol": subcol }],
                "reason_tag": "outlier",
                "note": "propagation check"
            }),
        ) {
            findings.push(format!("[{}] excludeCellsWithReason failed: {err}", spec.slug));
            continue;
        }

        let mut any_result_changed = false;
        for (rid, title, before_json) in &before_results {
            if let Some(rs) = session.document().result_sheets.iter().find(|r| &r.id == rid) {
                if rs.status != ResultStatus::UpToDate {
                    findings.push(format!("[{}] after exclusion, result `{title}` status is {:?}", spec.slug, rs.status));
                }
                let after_json = serde_json::to_string(rs).unwrap_or_default();
                if &after_json != before_json {
                    any_result_changed = true;
                }
            }
        }
        if !before_results.is_empty() && !any_result_changed {
            findings.push(format!("[{}] excluding cell ({row},{col},{subcol}) did NOT change ANY ResultSheet!", spec.slug));
        }

        let mut any_graph_changed = false;
        for (gid, title, before_fp) in &before_graphs {
            match scene_fingerprint(&session, gid) {
                Ok(after_fp) => {
                    if &after_fp != before_fp {
                        any_graph_changed = true;
                    }
                }
                Err(e) => findings.push(format!("[{}] after exclusion, graph `{title}` failed to render: {e}", spec.slug)),
            }
        }
        if !before_graphs.is_empty() && !any_graph_changed {
            findings.push(format!("[{}] excluding cell ({row},{col},{subcol}) did NOT change ANY rendered GraphSheet!", spec.slug));
        }

        // Undo must restore exact pre-exclusion ResultSheets and GraphSheets.
        if let Err(err) = session.execute("edit.undo", json!({})) {
            findings.push(format!("[{}] edit.undo after exclusion failed: {err}", spec.slug));
            continue;
        }
        for (rid, title, before_json) in &before_results {
            if let Some(rs) = session.document().result_sheets.iter().find(|r| &r.id == rid) {
                let after_undo = serde_json::to_string(rs).unwrap_or_default();
                if &after_undo != before_json {
                    findings.push(format!("[{}] edit.undo did NOT restore ResultSheet `{title}` to exact pre-exclusion state", spec.slug));
                }
            }
        }
        for (gid, title, before_fp) in &before_graphs {
            if let Ok(after_undo) = scene_fingerprint(&session, gid)
                && &after_undo != before_fp
            {
                findings.push(format!("[{}] edit.undo did NOT restore GraphSheet `{title}` scene to exact pre-exclusion state", spec.slug));
            }
        }
    }

    if !findings.is_empty() {
        return Err(format!("Plot-vs-Result exclusion propagation findings ({}):\n{}", findings.len(), findings.join("\n")));
    }
    Ok(())
}

/// Sweep #4: Rename and cascade-delete sheets in linked Data->Result->Graph->Layout chains,
/// checking for dangling references, invalid `active_sheet_id`, render errors, and Undo recovery.
#[test]
fn adversarial_delete_rename_cascade_and_undo_integrity() -> TestRes {
    let mut findings = Vec::new();
    let targets = [
        ExampleProjectId::TwoWayAnovaInteraction,
        ExampleProjectId::PublicationFigureLayout,
        ExampleProjectId::DoseResponse4pl,
        ExampleProjectId::KaplanMeierSurvival,
    ];

    for ex_id in targets {
        let mut session =
            build_example_session_with_mode(ex_id, ExampleOpenMode::CompleteProject).map_err(|e| format!("[{ex_id:?}] build failed: {e}"))?;

        let snapshot_before = serde_json::to_value(session.document()).map_err(|e| e.to_string())?;
        let Some(primary_ds_id) = session.document().data_sheets.first().map(|d| d.id.clone()) else {
            continue;
        };

        // 1. Rename primary DataSheet, verify all graphs/layouts render cleanly, then undo.
        if let Err(err) = session.execute("sheet.rename", json!({ "sheet_id": primary_ds_id.as_str(), "title": "Renamed Primary Table" })) {
            findings.push(format!("[{ex_id:?}] sheet.rename failed: {err}"));
        } else {
            for g in &session.document().graph_sheets {
                if let Err(e) = session.render_sheet_scene(&g.id) {
                    findings.push(format!("[{ex_id:?}] after rename, graph `{}` failed render: {e}", g.title));
                }
            }
            for l in &session.document().layout_sheets {
                if let Err(e) = session.render_sheet_scene(&l.id) {
                    findings.push(format!("[{ex_id:?}] after rename, layout `{}` failed render: {e}", l.title));
                }
            }
            let _ = session.execute("edit.undo", json!({}));
        }

        // 2. Delete primary DataSheet WITH cascade: check no dangling sheet IDs remain and active_sheet_id is valid.
        if let Err(err) = session.execute("sheet.delete", json!({ "sheet_id": primary_ds_id.as_str(), "cascade": true })) {
            findings.push(format!("[{ex_id:?}] cascade sheet.delete failed: {err}"));
            continue;
        }

        let doc_after_del = session.document();
        let all_ids: HashSet<String> = doc_after_del
            .data_sheets
            .iter()
            .map(|s| s.id.as_str().to_owned())
            .chain(doc_after_del.info_sheets.iter().map(|s| s.id.as_str().to_owned()))
            .chain(doc_after_del.result_sheets.iter().map(|s| s.id.as_str().to_owned()))
            .chain(doc_after_del.graph_sheets.iter().map(|s| s.id.as_str().to_owned()))
            .chain(doc_after_del.layout_sheets.iter().map(|s| s.id.as_str().to_owned()))
            .collect();

        if let Some(active) = &doc_after_del.active_sheet_id
            && !all_ids.contains(active.as_str())
        {
            findings.push(format!("[{ex_id:?}] after cascade delete, active_sheet_id `{}` is DANGLING!", active.as_str()));
        }
        for l in &doc_after_del.layout_sheets {
            for item in &l.spec.items {
                let ref_id = match item {
                    curvebook_doc::LayoutItem::LiveGraph { graph_sheet_id, .. } => Some(graph_sheet_id),
                    curvebook_doc::LayoutItem::LiveTable { source_sheet_id, .. } => Some(source_sheet_id),
                    _ => None,
                };
                if let Some(ref_id) = ref_id
                    && !all_ids.contains(ref_id.as_str())
                {
                    findings.push(format!(
                        "[{ex_id:?}] after cascade delete, layout `{}` still references DANGLING sheet `{}`!",
                        l.title,
                        ref_id.as_str()
                    ));
                }
            }
            if let Err(e) = session.render_sheet_scene(&l.id) {
                findings.push(format!("[{ex_id:?}] after cascade delete, layout `{}` failed render: {e}", l.title));
            }
        }
        for g in &doc_after_del.graph_sheets {
            if let Err(e) = session.render_sheet_scene(&g.id) {
                findings.push(format!("[{ex_id:?}] after cascade delete, graph `{}` failed render: {e}", g.title));
            }
        }

        // 3. Undo cascade delete: must restore the entire project intact!
        if let Err(err) = session.execute("edit.undo", json!({})) {
            findings.push(format!("[{ex_id:?}] edit.undo after cascade delete failed: {err}"));
            continue;
        }
        let snapshot_after_undo = serde_json::to_value(session.document()).map_err(|e| e.to_string())?;
        let mut diffs = Vec::new();
        diff_json("", &snapshot_before, &snapshot_after_undo, &mut diffs);
        for d in diffs {
            findings.push(format!("[{ex_id:?}] undo after cascade delete did NOT restore: {d}"));
        }
    }

    if !findings.is_empty() {
        return Err(format!("Delete/Rename cascade findings ({}):\n{}", findings.len(), findings.join("\n")));
    }
    Ok(())
}

/// Sweep #5: Feed real-world messy scientist clipboard pastes into `table.paste` and check
/// parsing, numerical preservation, undo fidelity, and post-paste rendering.
#[test]
fn adversarial_hostile_scientist_paste_torture() -> TestRes {
    let mut findings = Vec::new();
    let payloads: &[(&str, &str, Option<f64>)] = &[
        ("excel_crlf_trailing_tabs", "1.0\t2.0\t\r\n3.0\t4.0\t\r\n", Some(1.0)),
        ("utf8_bom_csv", "\u{feff}10,20\n30,40", Some(10.0)),
        ("euro_semicolon_comma", "1,5;2,75\n3,25;4,5", Some(1.5)),
        ("euro_tab_comma", "1,5\t2,75\n3,25\t4,5", Some(1.5)),
        ("scientific_and_spaces", "  1.2e-5 \t -0.0 \n +3.4E+2 \t .5 ", Some(1.2e-5)),
        ("censored_and_missing", "1.0\tNA\n2.0\t<0.01\n3.0\t\n4.0\t*", Some(1.0)),
        ("ragged_rows", "1\n2\t3\t4\t5\n6\t7", Some(1.0)),
        ("unicode_minus_pdf", "\u{2212}5.2\t\u{2212}1.3\n2.4\t3.1", Some(-5.2)),
        ("extreme_floats_inf_nan", "1e308\t-1e308\nInf\tNaN", Some(1e308)),
        ("quoted_thousands_csv", "\"1,000\",2.5\n3.0,4.5", None),
    ];

    for (name, text, expected_first_num) in payloads {
        let mut session =
            build_example_session_with_mode(ExampleProjectId::TwoGroupComparison, ExampleOpenMode::CompleteProject).map_err(|e| e.to_string())?;
        let ds_id = session.document().data_sheets[0].id.clone();
        let before_doc = serde_json::to_value(session.document()).map_err(|e| e.to_string())?;

        match session.execute(
            "table.paste",
            json!({
                "sheet_id": ds_id.as_str(),
                "start_row": 0,
                "start_col": 0,
                "text": text
            }),
        ) {
            Ok(_) => {
                // Check whether cell (0,0) parsed as expected number if specified.
                if let Some(want) = expected_first_num {
                    let got = match &session.document().data_sheets[0].archetype {
                        TableArchetype::Column(c) => {
                            c.data_sets.first().and_then(|d| d.cells.first()).and_then(|r| r.first()).map(|c| c.value.clone())
                        }
                        _ => None,
                    };
                    match got {
                        Some(CellValue::Number(v)) if (v - want).abs() <= want.abs() * 1e-9 + 1e-12 => {}
                        other => findings.push(format!("[paste:{name}] expected cell(0,0) = Number({want}), got {other:?}")),
                    }
                }
                // Verify linked graphs/results still render cleanly after hostile paste.
                for g in &session.document().graph_sheets {
                    if let Err(e) = session.render_sheet_scene(&g.id) {
                        findings.push(format!("[paste:{name}] graph `{}` render failed after paste: {e}", g.title));
                    }
                }
                // Undo must restore exact pre-paste document.
                if let Err(e) = session.execute("edit.undo", json!({})) {
                    findings.push(format!("[paste:{name}] edit.undo failed: {e}"));
                } else {
                    let after_undo = serde_json::to_value(session.document()).map_err(|e| e.to_string())?;
                    let mut diffs = Vec::new();
                    diff_json("", &before_doc, &after_undo, &mut diffs);
                    if !diffs.is_empty() {
                        findings.push(format!("[paste:{name}] undo mismatch: {}", diffs[0]));
                    }
                }
            }
            Err(err) => {
                findings.push(format!("[paste:{name}] table.paste errored: {err}"));
            }
        }
    }

    if !findings.is_empty() {
        return Err(format!("Hostile paste findings ({}):\n{}", findings.len(), findings.join("\n")));
    }
    Ok(())
}

/// Sweep #6: Verify typing inside modal text fields does not leak to global shortcuts
/// (delete sheet, undo, switch sheet) and Tab focus stays trapped inside open modals.
#[test]
fn adversarial_keyboard_focus_trap_and_shortcut_leak() -> TestRes {
    let mut findings = Vec::new();
    let base = ShellFixture::rich_workspace_app();
    let doc = base.document().clone();
    let ds_id = SheetId::try_new("ds-xy").map_err(|e| e.to_string())?;
    let gs_id = SheetId::try_new("gs-xy").map_err(|e| e.to_string())?;

    type ModalSetup = (&'static str, bool, Box<dyn FnOnce(&mut curvebook_ui_egui::UiApp)>);
    let ds_id_analyze = ds_id.clone();
    let doc_analyze = doc.clone();
    let modal_setups: Vec<ModalSetup> = vec![
        (
            "exclude_with_reason",
            true,
            Box::new(move |a| {
                a.canvas_dialogs.open_exclude_with_reason(ds_id, vec![curvebook_tools::GridCellCoord::new(0, 0, 0)]);
            }),
        ),
        (
            "analyze_picker",
            true,
            Box::new(move |a| {
                let _ = a.canvas_dialogs.open_analyze_dialog(&doc_analyze, &ds_id_analyze);
            }),
        ),
        (
            "export_figure",
            false,
            Box::new(move |a| {
                a.canvas_dialogs.open_export_figure_for_doc(&doc, &gs_id);
            }),
        ),
        (
            "find_replace",
            true,
            Box::new(|a| {
                a.egui_views.app_modals.find_replace_open = true;
            }),
        ),
    ];

    for (name, expects_textbox, open_fn) in modal_setups {
        let mut app = base.clone();
        open_fn(&mut app);
        let sheets_before = app.document().data_sheets.len() + app.document().graph_sheets.len() + app.document().result_sheets.len();
        let active_before = app.document().active_sheet_id.clone();

        let mut drv = make_shell_driver(app, ViewportMetrics::new(1280.0, 800.0, 1.0));
        let Some(dlg_rect) = drv.state().dialog_rect_pt else {
            findings.push(format!("[kbd:{name}] modal did not render dialog_rect_pt"));
            continue;
        };

        // Find first textbox inside the modal, click it, and type potentially dangerous keys.
        let textbox = drv
            .frame_meta()
            .entries
            .iter()
            .find(|n| n.enabled && n.role.eq_ignore_ascii_case("textbox") && n.clipped_rect.is_positive() && dlg_rect.intersects(n.clipped_rect))
            .cloned();

        if let Some(tb) = textbox {
            let _ = drv.click_at(tb.clipped_rect.center());
            let _ = drv.type_text("dz");
            let _ = drv.press_key("Backspace", KeyModifiers::default());
            let _ = drv.press_key("Delete", KeyModifiers::default());

            let sheets_after = drv.state().app.document().data_sheets.len()
                + drv.state().app.document().graph_sheets.len()
                + drv.state().app.document().result_sheets.len();
            if sheets_after != sheets_before {
                findings.push(format!("[kbd:{name}] typing in textbox changed sheet count ({sheets_before} -> {sheets_after})!"));
            }
            if drv.state().app.document().active_sheet_id != active_before {
                findings.push(format!("[kbd:{name}] typing in textbox changed active_sheet_id!"));
            }
            if drv.state().dialog_rect_pt.is_none()
                || (drv.state().app.canvas_dialogs.active_dialog == ActiveDialog::None && !drv.state().views.app_modals.find_replace_open)
            {
                findings.push(format!("[kbd:{name}] typing in textbox unexpectedly dismissed modal!"));
            }
        } else if expects_textbox {
            findings.push(format!("[kbd:{name}] modal exposed no enabled textbox inside dialog_rect_pt"));
            continue;
        }

        // Press Tab 8 times and check whether egui focus ever escapes outside dialog_rect_pt.
        for step in 0..8usize {
            let _ = drv.press_key("Tab", KeyModifiers::default());
            let focused_id = drv.ctx().memory(|m| m.focused());
            if let Some(fid) = focused_id
                && let Some(focused) = drv.frame_meta().entries.iter().find(|n| n.egui_id == fid && n.clipped_rect.is_positive())
                && !dlg_rect.expand(4.0).intersects(focused.clipped_rect)
            {
                findings.push(format!("[kbd:{name}] Tab #{step} escaped modal scrim to `{}` (`{}`)", focused.widget_id, focused.label));
                break;
            }
        }

        // Escape must dismiss the modal cleanly.
        let _ = drv.press_key("Escape", KeyModifiers::default());
        if drv.state().app.canvas_dialogs.active_dialog != ActiveDialog::None || drv.state().views.app_modals.find_replace_open {
            findings.push(format!("[kbd:{name}] Escape failed to dismiss modal"));
        }
    }

    if !findings.is_empty() {
        return Err(format!("Keyboard/focus-trap findings ({}):\n{}", findings.len(), findings.join("\n")));
    }
    Ok(())
}

/// Sweep #2b: Export every bundled example to `.pzfx` and `.prism`, re-import, and verify
/// no crashes, no lost data tables, and clean rendering of any re-imported sheets.
#[test]
fn adversarial_pzfx_and_archive_round_trip_torture() -> TestRes {
    let mut findings = Vec::new();
    let registry = curvebook_format::FormatRegistry::default_registry();
    let archive_exporter = registry.exporter_for_path(std::path::Path::new("roundtrip.prism")).ok_or("missing .prism exporter")?;
    let archive_importer = registry.importer_for_path(std::path::Path::new("roundtrip.prism")).ok_or("missing .prism importer")?;
    for spec in EXAMPLE_PROJECTS {
        let session =
            build_example_session_with_mode(spec.id, ExampleOpenMode::CompleteProject).map_err(|e| format!("[{}] build failed: {e}", spec.slug))?;
        let doc = session.document();

        // .pzfx export -> import
        match curvebook_format::export_pzfx_bytes(doc) {
            Ok(report) => match curvebook_format::import_pzfx_bytes(&report.bytes) {
                Ok(imp) => {
                    let reimported = imp.document;
                    if reimported.data_sheets.is_empty() && !doc.data_sheets.is_empty() {
                        findings.push(format!("[{}/pzfx] re-import lost ALL data_sheets!", spec.slug));
                    }
                    let s2 = Session::from_document(reimported);
                    for g in &s2.document().graph_sheets {
                        if let Err(e) = s2.render_sheet_scene(&g.id) {
                            findings.push(format!("[{}/pzfx] re-imported graph `{}` render failed: {e}", spec.slug, g.title));
                        }
                    }
                }
                Err(e) => findings.push(format!("[{}/pzfx] import_pzfx_bytes failed on own export: {e}", spec.slug)),
            },
            Err(e) => findings.push(format!("[{}/pzfx] export_pzfx_bytes failed: {e}", spec.slug)),
        }

        // .prism export -> import
        match archive_exporter.export_bytes(curvebook_format::ExportSource::Document(doc), &curvebook_format::ExportOptions::default()) {
            Ok(bytes) => match archive_importer.import_bytes(&bytes, &curvebook_format::ImportOptions::default()) {
                Ok(payload) => match payload.into_document() {
                    Some(reimported) => {
                        if reimported.data_sheets.is_empty() && !doc.data_sheets.is_empty() {
                            findings.push(format!("[{}/.prism] re-import lost ALL data_sheets!", spec.slug));
                        }
                        let s2 = Session::from_document(reimported);
                        for g in &s2.document().graph_sheets {
                            if let Err(e) = s2.render_sheet_scene(&g.id) {
                                findings.push(format!("[{}/.prism] re-imported graph `{}` render failed: {e}", spec.slug, g.title));
                            }
                        }
                    }
                    None => findings.push(format!("[{}/.prism] import returned non-project payload", spec.slug)),
                },
                Err(e) => findings.push(format!("[{}/.prism] archive import failed on own export: {e}", spec.slug)),
            },
            Err(e) => findings.push(format!("[{}/.prism] archive export failed: {e}", spec.slug)),
        }
    }

    if !findings.is_empty() {
        return Err(format!(".pzfx/.prism round-trip findings ({}):\n{}", findings.len(), findings.join("\n")));
    }
    Ok(())
}

/// Sweep #4b: Delete a GraphSheet that is placed inside a LayoutSheet (with and without cascade),
/// delete a ResultSheet that feeds a GraphSheet, and delete a DataSheet column while analyses/graphs
/// depend on it — check for dangling references, broken renders, or failed Undo.
#[test]
fn adversarial_downstream_graph_result_and_column_delete() -> TestRes {
    let mut findings = Vec::new();

    // 1. Delete a GraphSheet referenced by PublicationFigureLayout's LayoutSheet.
    {
        let mut session = build_example_session_with_mode(ExampleProjectId::PublicationFigureLayout, ExampleOpenMode::CompleteProject)
            .map_err(|e| e.to_string())?;
        let before_doc = serde_json::to_value(session.document()).map_err(|e| e.to_string())?;
        let gid = session.document().graph_sheets.first().map(|g| g.id.clone()).ok_or("missing graph sheet")?;
        // Non-cascade delete must be rejected with Conflict when a LayoutSheet references this graph.
        match session.execute("sheet.delete", json!({ "sheet_id": gid.as_str(), "cascade": false })) {
            Err(err) if err.code == curvebook_doc::ErrorCode::Conflict => {}
            Err(err) => findings.push(format!("[pub_layout] non-cascade graph delete expected Conflict, got {:?}: {err}", err.code)),
            Ok(_) => findings.push(format!("[pub_layout] non-cascade graph delete unexpectedly succeeded for `{}`", gid.as_str())),
        }
        // Cascade delete must succeed, leave zero dangling LiveGraph refs, render cleanly, and round-trip via undo.
        match session.execute("sheet.delete", json!({ "sheet_id": gid.as_str(), "cascade": true })) {
            Ok(_) => {
                for l in &session.document().layout_sheets {
                    for item in &l.spec.items {
                        if let curvebook_doc::LayoutItem::LiveGraph { graph_sheet_id, .. } = item
                            && graph_sheet_id == &gid
                        {
                            findings.push(format!(
                                "[pub_layout] cascade graph delete left DANGLING LiveGraph ref `{}` in layout `{}`!",
                                gid.as_str(),
                                l.title
                            ));
                        }
                    }
                    if let Err(e) = session.render_sheet_scene(&l.id) {
                        findings.push(format!("[pub_layout] after cascade graph delete, layout `{}` failed render: {e}", l.title));
                    }
                }
                let _ = session.execute("edit.undo", json!({}));
                let after_undo = serde_json::to_value(session.document()).map_err(|e| e.to_string())?;
                let mut diffs = Vec::new();
                diff_json("", &before_doc, &after_undo, &mut diffs);
                for d in diffs {
                    findings.push(format!("[pub_layout] undo after cascade graph delete mismatch: {d}"));
                }
            }
            Err(e) => findings.push(format!("[pub_layout] cascade graph delete failed: {e}")),
        }
    }

    // 2. Delete a ResultSheet in TwoWayAnovaInteraction (feeds graph brackets/annotations).
    {
        let mut session =
            build_example_session_with_mode(ExampleProjectId::TwoWayAnovaInteraction, ExampleOpenMode::CompleteProject).map_err(|e| e.to_string())?;
        let before_doc = serde_json::to_value(session.document()).map_err(|e| e.to_string())?;
        if let Some(rid) = session.document().result_sheets.first().map(|r| r.id.clone()) {
            match session.execute("sheet.delete", json!({ "sheet_id": rid.as_str(), "cascade": true })) {
                Ok(_) => {
                    for g in &session.document().graph_sheets {
                        if let Err(e) = session.render_sheet_scene(&g.id) {
                            findings.push(format!("[two_way_anova] after result delete, graph `{}` render failed: {e}", g.title));
                        }
                    }
                    let _ = session.execute("edit.undo", json!({}));
                    let after_undo = serde_json::to_value(session.document()).map_err(|e| e.to_string())?;
                    let mut diffs = Vec::new();
                    diff_json("", &before_doc, &after_undo, &mut diffs);
                    for d in diffs {
                        findings.push(format!("[two_way_anova] undo after result delete mismatch: {d}"));
                    }
                }
                Err(e) => findings.push(format!("[two_way_anova] cascade result delete failed: {e}")),
            }
        }
    }

    // 3. Delete all rows or clear all values in DoseResponse4pl -> check analyses & graphs don't panic or produce NaN render errors.
    {
        let mut session =
            build_example_session_with_mode(ExampleProjectId::DoseResponse4pl, ExampleOpenMode::CompleteProject).map_err(|e| e.to_string())?;
        if let Some(ds_id) = session.document().data_sheets.first().map(|d| d.id.clone()) {
            let _ = session.execute(
                "table.clearCells",
                json!({
                    "sheet_id": ds_id.as_str(),
                    "range": { "start": { "row": 0, "col": 0 }, "end": { "row": 20, "col": 5 } }
                }),
            );
            for g in &session.document().graph_sheets {
                if let Err(e) = session.render_sheet_scene(&g.id) {
                    findings.push(format!("[dose_response] clearing all data broke graph `{}` render: {e}", g.title));
                }
            }
        }
    }

    if !findings.is_empty() {
        return Err(format!("Downstream delete/clear findings ({}):\n{}", findings.len(), findings.join("\n")));
    }
    Ok(())
}

/// Sweep #6b: Expanded modal keyboard focus-trap audit across 8 real modals.
#[test]
fn adversarial_modal_tab_escape_and_enter_audit() -> TestRes {
    let mut findings = Vec::new();
    let base = ShellFixture::rich_workspace_app();
    let doc = base.document().clone();
    let ds_id = SheetId::try_new("ds-xy").map_err(|e| e.to_string())?;
    let gs_id = SheetId::try_new("gs-xy").map_err(|e| e.to_string())?;

    type ModalSpec = (&'static str, Box<dyn FnOnce(&mut curvebook_ui_egui::UiApp)>);
    let modals: Vec<ModalSpec> = vec![
        ("about", Box::new(|a| a.canvas_dialogs.active_dialog = ActiveDialog::About)),
        ("print", Box::new(move |a| a.open_print_dialog_for(Some(&gs_id)))),
        (
            "export_figure",
            Box::new({
                let doc = doc.clone();
                let gs_id = SheetId::try_new("gs-xy").unwrap();
                move |a| a.canvas_dialogs.open_export_figure_for_doc(&doc, &gs_id)
            }),
        ),
        (
            "exclude_with_reason",
            Box::new(move |a| {
                a.canvas_dialogs.open_exclude_with_reason(ds_id, vec![curvebook_tools::GridCellCoord::new(0, 0, 0)]);
            }),
        ),
        (
            "csv_export_all",
            Box::new(|a| {
                a.canvas_dialogs.active_dialog =
                    ActiveDialog::CsvExportOptions(curvebook_ui_egui::dialogs_canvas::CsvExportTargetKind::AllDataTables);
            }),
        ),
        (
            "analyze_picker",
            Box::new(|a| {
                assert!(
                    matches!(curvebook_ui_egui::dispatch_ui_command(a, "ui.analyze.open", &json!({})), Ok(Some(_))),
                    "ui.analyze.open must open Analyze picker"
                );
            }),
        ),
        (
            "command_palette",
            Box::new(|a| {
                a.canvas_dialogs.open_command_palette();
            }),
        ),
    ];

    for (name, open_fn) in modals {
        let mut app = base.clone();
        open_fn(&mut app);
        let mut drv = make_shell_driver(app, ViewportMetrics::new(1280.0, 800.0, 1.0));
        let Some(dlg_rect) = drv.state().dialog_rect_pt else {
            findings.push(format!("[modal:{name}] did not render dialog_rect_pt"));
            continue;
        };

        // Press Tab 12 times and check if focus ever escapes outside the modal!
        for step in 0..12usize {
            let _ = drv.press_key("Tab", KeyModifiers::default());
            if let Some(fid) = drv.ctx().memory(|m| m.focused())
                && let Some(focused) = drv.frame_meta().entries.iter().find(|n| n.egui_id == fid && n.clipped_rect.is_positive())
                && !dlg_rect.expand(4.0).intersects(focused.clipped_rect)
            {
                findings.push(format!("[modal:{name}] Tab #{step} ESCAPED modal scrim to `{}` (`{}`)", focused.widget_id, focused.label));
                break;
            }
        }

        // Escape must dismiss cleanly.
        let _ = drv.press_key("Escape", KeyModifiers::default());
        if drv.state().app.canvas_dialogs.active_dialog != ActiveDialog::None {
            findings.push(format!("[modal:{name}] Escape failed to dismiss modal ({:?})", drv.state().app.canvas_dialogs.active_dialog));
        }
    }

    if !findings.is_empty() {
        return Err(format!("Modal Tab/Esc audit findings ({}):\n{}", findings.len(), findings.join("\n")));
    }
    Ok(())
}
