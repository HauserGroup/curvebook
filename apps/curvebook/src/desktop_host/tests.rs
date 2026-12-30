#![forbid(unsafe_code)]

//! Unit tests for desktop host runtime, clipboard, batch export, and menu routing.

use super::file_ops::{
    ExportBatchStep, MAX_EXPORT_TABLE_FILENAME_BYTES, NATIVE_EXPORT_SPECS, classify_and_load_path, export_name_collision_key,
    is_windows_reserved_device_name, native_export_spec_for_command, write_staged_export_batch_with_hook,
};
use super::*;

#[cfg(test)]
mod desktop_host_tests {
    use super::{DesktopHostConfig, DesktopHostEvent, DesktopHostRuntime};
    use curvebook_doc::{Cell, CellCoord, CellValue, ColumnDesignHint, ColumnTable, DataSheet, GraphSheet, ProjectDocument, SheetId, TableArchetype};
    use curvebook_engine::Session;
    use curvebook_ui_egui::interaction::ViewportMetrics;
    use serde_json::json;

    fn cell_number(ds: &DataSheet, row: usize, col: usize) -> Option<f64> {
        match ds.cell(CellCoord::new(row, col, 0))?.value {
            CellValue::Number(v) => Some(v),
            _ => None,
        }
    }

    #[test]
    fn desktop_host_large_2x5000_copy_and_cut_do_not_truncate_at_4096_cells() -> Result<(), String> {
        let rows = 5_000usize;
        let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, rows).map_err(|e| e.to_string())?;
        for r in 0..rows {
            col.data_sets[0].cells[r][0] = Cell::number((r + 1) as f64);
            col.data_sets[1].cells[r][0] = Cell::number((10_000 + r + 1) as f64);
        }
        let mut doc = ProjectDocument::new("Host Large Clipboard").map_err(|e| e.to_string())?;
        let ds = DataSheet::new("ds-large", "Large", TableArchetype::Column(col)).map_err(|e| e.to_string())?;
        doc.add_data_sheet(ds).map_err(|e| e.to_string())?;
        doc.active_sheet_id = Some(SheetId::new("ds-large"));

        let mut rt = DesktopHostRuntime::new(DesktopHostConfig {
            clipboard_adapter: Some(std::sync::Arc::new(curvebook_ui_egui::StubPlatformClipboardAdapter::new())),
            ..DesktopHostConfig::default()
        });
        let wid = rt.open_window_with_session(Session::from_document(doc), ViewportMetrics::new(1280.0, 800.0, 1.0), false)?;
        {
            let win = rt.window_mut(wid)?;
            let ds = win.app.document().data_sheet(&SheetId::new("ds-large")).ok_or("missing ds-large")?.clone();
            win.app.grid.select_single_for_sheet(&ds.id, CellCoord::new(0, 0, 0).into());
            win.app.grid.extend_shift_range(&ds, CellCoord::new(rows - 1, 1, 0).into());
        }

        let out = rt.cut_selection(wid)?;
        assert!(out.handled);
        let tsv = rt.clipboard_text.as_deref().ok_or("missing host clipboard_text")?;
        let lines: Vec<&str> = tsv.lines().collect();
        assert_eq!(lines.len(), rows);
        assert_eq!(lines.first().copied(), Some("1\t10001"));
        assert_eq!(lines.last().copied(), Some("5000\t15000"));

        let ds = rt.window(wid)?.app.document().data_sheet(&SheetId::new("ds-large")).ok_or("missing ds-large")?;
        assert!(ds.cell(CellCoord::new(rows - 1, 1, 0)).is_some_and(Cell::is_empty));
        Ok(())
    }

    #[test]
    fn desktop_host_discontiguous_cut_leaves_unselected_interior_cells_intact() -> Result<(), String> {
        let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 6).map_err(|e| e.to_string())?;
        for r in 0..6 {
            for (c, ds) in col.data_sets.iter_mut().enumerate() {
                ds.cells[r][0] = Cell::number(((r + 1) * 10 + (c + 1)) as f64);
            }
        }
        let mut doc = ProjectDocument::new("Host Discontiguous Cut").map_err(|e| e.to_string())?;
        let ds = DataSheet::new("ds-1", "Table", TableArchetype::Column(col)).map_err(|e| e.to_string())?;
        doc.add_data_sheet(ds).map_err(|e| e.to_string())?;
        doc.active_sheet_id = Some(SheetId::new("ds-1"));

        let mut rt = DesktopHostRuntime::new(DesktopHostConfig {
            clipboard_adapter: Some(std::sync::Arc::new(curvebook_ui_egui::StubPlatformClipboardAdapter::new())),
            ..DesktopHostConfig::default()
        });
        let wid = rt.open_window_with_session(Session::from_document(doc), ViewportMetrics::new(1280.0, 800.0, 1.0), false)?;
        {
            let win = rt.window_mut(wid)?;
            let ds = win.app.document().data_sheet(&SheetId::new("ds-1")).ok_or("missing ds-1")?.clone();
            win.app.grid.select_single_for_sheet(&ds.id, CellCoord::new(0, 0, 0).into());
            win.app.grid.toggle_cmd_selection(&ds, CellCoord::new(4, 2, 0).into());
        }

        let out = rt.cut_selection(wid)?;
        assert!(out.handled);
        let tsv = rt.clipboard_text.as_deref().ok_or("missing host clipboard_text")?;
        assert!(tsv.contains("11") && tsv.contains("53") && !tsv.contains("22"), "unexpected TSV: {tsv:?}");

        let ds = rt.window(wid)?.app.document().data_sheet(&SheetId::new("ds-1")).ok_or("missing ds-1")?;
        assert!(ds.cell(CellCoord::new(0, 0, 0)).is_some_and(Cell::is_empty));
        assert!(ds.cell(CellCoord::new(4, 2, 0)).is_some_and(Cell::is_empty));
        assert_eq!(cell_number(ds, 1, 1), Some(22.0));
        Ok(())
    }

    #[test]
    fn desktop_host_paste_link_opener_sets_target_sheet_id_without_clobbering_source_sheet_id() -> Result<(), String> {
        let mut doc = ProjectDocument::new("Host Import Opener").map_err(|e| e.to_string())?;
        let col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2).map_err(|e| e.to_string())?;
        let ds_a = DataSheet::new("ds-a", "A", TableArchetype::Column(col)).map_err(|e| e.to_string())?;
        let graph = GraphSheet::new_uninitialized_for_data("g-1", &ds_a).map_err(|e| e.to_string())?;
        doc.add_data_sheet(ds_a).map_err(|e| e.to_string())?;
        doc.add_graph_sheet(graph).map_err(|e| e.to_string())?;
        doc.active_sheet_id = Some(SheetId::new("ds-a"));

        let mut rt = DesktopHostRuntime::new(DesktopHostConfig::default());
        let wid = rt.open_window_with_session(Session::from_document(doc), ViewportMetrics::new(1280.0, 800.0, 1.0), false)?;
        let _ = rt.dispatch(DesktopHostEvent::MenuAction { window_id: wid, command_id: String::from("table.pasteLink") })?;
        let wiz = &rt.window(wid)?.app.grid.import;
        assert!(wiz.open && wiz.is_live_link);
        assert_eq!(wiz.target_sheet_id, Some(SheetId::new("ds-a")));
        assert_eq!(wiz.source_sheet_id, None, "desktop opener must not overwrite source_sheet_id with target");

        // When a Graph is active, opening Paste Link must leave target_sheet_id = None (never defaulting to source A).
        rt.window_mut(wid)?.app.execute_command("sheet.select", json!({ "sheet_id": "g-1" })).map_err(|e| e.to_string())?;
        let _ = rt.dispatch(DesktopHostEvent::MenuAction { window_id: wid, command_id: String::from("table.pasteLink") })?;
        let wiz2 = &rt.window(wid)?.app.grid.import;
        assert_eq!(wiz2.target_sheet_id, None, "graph-active opener must not silently target primary source sheet");
        Ok(())
    }

    #[test]
    fn desktop_host_menu_cut_and_result_sheet_copy_work_cleanly() -> Result<(), String> {
        let mut doc = ProjectDocument::new("Host Cut & Result Copy").map_err(|e| e.to_string())?;
        let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 3).map_err(|e| e.to_string())?;
        col.data_sets[0].cells[0][0] = Cell::number(10.0);
        col.data_sets[1].cells[0][0] = Cell::number(20.0);
        col.data_sets[0].cells[1][0] = Cell::number(30.0);
        col.data_sets[1].cells[1][0] = Cell::number(40.0);
        let ds = DataSheet::new("ds-1", "Table", TableArchetype::Column(col)).map_err(|e| e.to_string())?;
        doc.add_data_sheet(ds).map_err(|e| e.to_string())?;
        doc.active_sheet_id = Some(SheetId::new("ds-1"));

        let mut rt = DesktopHostRuntime::new(DesktopHostConfig {
            clipboard_adapter: Some(std::sync::Arc::new(curvebook_ui_egui::StubPlatformClipboardAdapter::new())),
            ..DesktopHostConfig::default()
        });
        let wid = rt.open_window_with_session(Session::from_document(doc), ViewportMetrics::new(1280.0, 800.0, 1.0), false)?;
        rt.window_mut(wid)?.app.grid.select_single_for_sheet(&SheetId::new("ds-1"), CellCoord::new(0, 0, 0).into());

        // `edit.cut` via host menu action copies and clears cell.
        let cut_out = rt.dispatch(DesktopHostEvent::MenuAction { window_id: wid, command_id: String::from("edit.cut") })?;
        assert!(cut_out.handled, "edit.cut host menu action should handle DataSheet selection");
        assert!(rt.clipboard_text.as_deref().is_some_and(|t| t.contains("10")));
        let ds_after = rt.window(wid)?.app.document().data_sheet(&SheetId::new("ds-1")).ok_or("missing ds-1")?;
        assert!(ds_after.cell(CellCoord::new(0, 0, 0)).is_some_and(Cell::is_empty));

        // Paste back and run analysis, then test `edit.copy` on ResultSheet.
        let _ = rt.window_mut(wid)?.app.execute_command("table.setCell", json!({ "sheet_id": "ds-1", "row": 0, "col": 0, "value": 10.0 }));
        let res = rt
            .window_mut(wid)?
            .app
            .execute_command(
                "analysis.run",
                json!({
                    "source_sheet_id": "ds-1",
                    "kind": {
                        "DescriptiveStats": {
                            "aggregation": "PerSubcolumn",
                            "custom_upper_percentile": null,
                            "run_normality_battery": false,
                            "hypothetical_value": null
                        }
                    }
                }),
            )
            .map_err(|e| e.to_string())?;
        let rs_id = res.payload["sheet_id"].as_str().ok_or("missing result sheet_id")?.to_owned();
        let _ = rt.window_mut(wid)?.app.execute_command("sheet.select", json!({ "sheet_id": rs_id }));

        rt.clipboard_text = None;
        let copy_out = rt.dispatch(DesktopHostEvent::MenuAction { window_id: wid, command_id: String::from("edit.copy") })?;
        assert!(copy_out.handled, "edit.copy on ResultSheet should copy active tab TSV");
        assert!(rt.clipboard_text.as_deref().is_some_and(|t| !t.trim().is_empty()), "expected non-empty ResultSheet TSV");
        Ok(())
    }

    #[test]
    fn gap_07_05_plan_all_tables_export_paths_unicode_length_and_windows_reserved_names() -> Result<(), String> {
        let dir = fresh_test_dir("export-plan-names")?;
        let confined = curvebook_platform::ConfinedDir::open_ambient(&dir).map_err(|e| e.to_string())?;

        // 1. Unicode case-folding deduplicates `"Überblick"` and `"überblick"`.
        let unicode_plan = super::plan_all_tables_export_names_in_dir(
            &confined,
            vec![(SheetId::new("u1"), String::from("Überblick")), (SheetId::new("u2"), String::from("überblick"))],
            "csv",
            false,
        )?;
        let u_names: Vec<String> = unicode_plan.iter().map(|(_, n)| n.clone()).collect();
        assert_eq!(u_names.len(), 2);
        assert_ne!(u_names[0].to_lowercase(), u_names[1].to_lowercase(), "Unicode case pairs must not collide: {u_names:?}");
        assert_eq!(u_names[0], "Überblick.csv");
        assert_eq!(u_names[1], "überblick-2.csv");

        // 2. 4096-byte ASCII & multi-byte UTF-8 titles are capped safely below 255 bytes on UTF-8 boundaries.
        let long_ascii = "A".repeat(4096);
        let long_utf8 = "α".repeat(2048); // 4096 bytes
        let long_plan = super::plan_all_tables_export_names_in_dir(
            &confined,
            vec![
                (SheetId::new("l1"), long_ascii.clone()),
                (SheetId::new("l2"), long_ascii),
                (SheetId::new("l3"), long_utf8.clone()),
                (SheetId::new("l4"), long_utf8),
            ],
            "csv",
            false,
        )?;
        let mut seen_lower = std::collections::HashSet::new();
        for (_, fname) in &long_plan {
            assert!(fname.len() <= super::MAX_EXPORT_TABLE_FILENAME_BYTES && fname.len() < 255, "filename too long ({} B): {fname}", fname.len());
            assert!(fname.ends_with(".csv"));
            assert!(seen_lower.insert(fname.to_lowercase()), "duplicate folded filename: {fname}");
        }

        // 3. Windows reserved device names (bare or with extension, any case) are guarded.
        let reserved_inputs = ["CON", "con", "PRN", "AUX", "NUL", "nul.csv", "COM1", "com9.txt", "LPT1", "lpt9.backup"];
        let reserved_plan = super::plan_all_tables_export_names_in_dir(
            &confined,
            reserved_inputs.iter().enumerate().map(|(i, t)| (SheetId::new(format!("r{i}")), (*t).to_owned())).collect(),
            "csv",
            false,
        )?;
        let mut seen_reserved = std::collections::HashSet::new();
        for (_, fname) in &reserved_plan {
            assert!(!super::is_windows_reserved_device_name(fname), "planned filename must not be Windows reserved device name: {fname}");
            assert!(fname.starts_with("table_"), "expected table_ prefix on reserved name, got: {fname}");
            assert!(seen_reserved.insert(fname.to_lowercase()), "duplicate reserved filename: {fname}");
        }
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn cb_621_unsearchable_export_dir_returns_error_instead_of_infinite_loop() -> Result<(), String> {
        use std::os::unix::fs::PermissionsExt as _;

        let dir = fresh_test_dir("cb-621-unsearchable")?;
        let confined = curvebook_platform::ConfinedDir::open_ambient(&dir).map_err(|e| e.to_string())?;
        // Remove execute/search bit so `fstatat` inside `confined` fails with EACCES (unless running as root).
        let prev_mode = std::fs::metadata(&dir).map_err(|e| e.to_string())?.permissions().mode();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o444)).map_err(|e| e.to_string())?;

        let probe = super::export_entry_is_occupied_in_dir(&confined, "table.csv");
        let plan = super::plan_all_tables_export_names_in_dir(&confined, vec![(SheetId::new("t1"), String::from("Table"))], "csv", true);

        let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(prev_mode));
        let _ = std::fs::remove_dir_all(&dir);

        // If the test user cannot bypass DAC (normal non-root developer/CI), both calls must surface Err.
        if probe.is_err() {
            assert!(plan.is_err(), "plan_all_tables_export_names_in_dir must propagate EACCES instead of looping");
        }
        Ok(())
    }

    #[test]
    fn gap_07_05_staged_batch_export_rolls_back_cleanly_on_mid_batch_error() -> Result<(), String> {
        let dir = std::env::temp_dir().join(format!("cb-gap0705-rollback-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;

        let existing = dir.join("TableA.csv");
        let created = dir.join("TableB.csv");
        let failing = dir.join("TableC.csv");
        let orig_bytes = b"precious,original\n1,2\n";
        std::fs::write(&existing, orig_bytes).map_err(|e| e.to_string())?;

        let entries = vec![
            (existing.clone(), b"new,a\n9,9\n".to_vec()),
            (created.clone(), b"new,b\n8,8\n".to_vec()),
            (failing.clone(), b"new,c\n7,7\n".to_vec()),
        ];
        let err = super::write_staged_export_batch_with_hook(&dir, &entries, |step| match step {
            super::ExportBatchStep::Commit { idx: 2, .. } => Err(String::from("simulated mid-batch I/O error")),
            _ => Ok(()),
        })
        .expect_err("mid-batch error must abort and roll back");
        assert!(err.to_string().contains("simulated mid-batch I/O error"));

        assert_eq!(std::fs::read(&existing).map_err(|e| e.to_string())?, orig_bytes, "earlier replaced file must be restored byte-for-byte");
        assert!(!created.exists(), "earlier newly created file must be rolled back");
        assert!(!failing.exists(), "failing target must not exist");
        // Staged files and backups use platform-generated names, so check the whole folder.
        let remaining = sorted_dir_names(&dir)?;
        assert_eq!(remaining, vec![String::from("TableA.csv")], "staging/backup temp files leaked");
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    fn sorted_dir_names(dir: &std::path::Path) -> Result<Vec<String>, String> {
        let mut names: Vec<String> =
            std::fs::read_dir(dir).map_err(|e| e.to_string())?.filter_map(Result::ok).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        Ok(names)
    }

    fn fresh_test_dir(tag: &str) -> Result<std::path::PathBuf, String> {
        let dir = std::env::temp_dir().join(format!("cb-r036-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        // The exporter reports resolved target paths; hand out the canonical spelling so paths
        // compare equal on hosts whose temp dir sits behind a symlink (macOS `/var`).
        std::fs::canonicalize(&dir).map_err(|e| e.to_string())
    }

    /// `R0.36`: replacing files never moves the original away, so every replaced target exists at
    /// every step of commit and rollback, and a backup the rollback cannot restore is named in the error.
    #[test]
    fn r0_36_batch_export_never_leaves_replaced_target_missing_and_names_leftover_backup() -> Result<(), String> {
        let dir = fresh_test_dir("export-missing")?;
        let first = dir.join("First.csv");
        let second = dir.join("Second.csv");
        let third = dir.join("Third.csv");
        std::fs::write(&first, b"first,original\n").map_err(|e| e.to_string())?;
        std::fs::write(&second, b"second,original\n").map_err(|e| e.to_string())?;
        let entries =
            vec![(first.clone(), b"first,new\n".to_vec()), (second.clone(), b"second,new\n".to_vec()), (third.clone(), b"third,new\n".to_vec())];

        let mut missing_seen: Vec<String> = Vec::new();
        let mut restore_targets: Vec<std::path::PathBuf> = Vec::new();
        let err = super::write_staged_export_batch_with_hook(&dir, &entries, |step| {
            for target in [&first, &second] {
                if !target.exists() {
                    missing_seen.push(format!("{step:?}: {} missing", target.display()));
                }
            }
            if let super::ExportBatchStep::Restore { backup, .. } = step
                && !backup.is_file()
            {
                missing_seen.push(format!("{step:?}: backup missing"));
            }
            match step {
                super::ExportBatchStep::Commit { idx: 2, .. } => Err(String::from("simulated commit failure")),
                super::ExportBatchStep::Restore { idx: 0, target, .. } => {
                    restore_targets.push(target.to_path_buf());
                    Err(String::from("simulated restore failure"))
                }
                super::ExportBatchStep::Restore { target, .. } => {
                    restore_targets.push(target.to_path_buf());
                    Ok(())
                }
                super::ExportBatchStep::Commit { .. } => Ok(()),
            }
        })
        .expect_err("batch must fail");
        assert!(missing_seen.is_empty(), "a replaced target went missing mid-batch: {missing_seen:?}");
        assert_eq!(restore_targets, vec![second.clone(), first.clone()], "rollback restores committed entries in reverse order");
        let err_msg = err.to_string();
        assert!(err_msg.contains("simulated commit failure") && err_msg.contains("simulated restore failure"), "{err_msg}");

        // `Second.csv` was restored; `First.csv` still exists (with the new bytes) and its previous
        // contents survive in a backup file that the error names.
        assert_eq!(std::fs::read(&second).map_err(|e| e.to_string())?, b"second,original\n");
        assert_eq!(std::fs::read(&first).map_err(|e| e.to_string())?, b"first,new\n");
        assert!(!third.exists());
        let leftovers: Vec<String> = sorted_dir_names(&dir)?.into_iter().filter(|n| n.starts_with('.')).collect();
        assert_eq!(leftovers.len(), 1, "exactly one backup must remain: {leftovers:?}");
        let backup = dir.join(leftovers.first().ok_or("no backup left")?);
        assert!(err_msg.contains(&backup.display().to_string()), "error must name leftover backup `{}`: {err_msg}", backup.display());
        assert_eq!(std::fs::read(&backup).map_err(|e| e.to_string())?, b"first,original\n");
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    /// `R0.36`: a destination that was free when the batch started but exists at commit time (for
    /// example because an earlier entry wrote it under a name the disk folds together) is a
    /// conflict, never an overwrite.
    #[test]
    fn r0_36_batch_export_refuses_destination_written_during_the_batch() -> Result<(), String> {
        let dir = fresh_test_dir("export-appeared")?;
        let first = dir.join("One.csv");
        let second = dir.join("Two.csv");
        let entries = vec![(first.clone(), b"one\n".to_vec()), (second.clone(), b"two\n".to_vec())];
        let err = super::write_staged_export_batch_with_hook(&dir, &entries, |step| {
            if let super::ExportBatchStep::Commit { idx: 1, target } = step {
                std::fs::write(target, b"someone else's data\n").map_err(|e| e.to_string())?;
            }
            Ok(())
        })
        .expect_err("destination that appeared mid-batch must abort the batch");
        let err_msg = err.to_string();
        assert!(err_msg.contains("Two.csv") && err_msg.contains("not overwritten"), "{err_msg}");
        assert_eq!(std::fs::read(&second).map_err(|e| e.to_string())?, b"someone else's data\n");
        assert!(!first.exists(), "earlier entry must be rolled back");
        assert_eq!(sorted_dir_names(&dir)?, vec![String::from("Two.csv")]);
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    /// `R0.36`: NFC and NFD spellings of one title are the same file name on APFS, so the planner
    /// suffixes the second one and the writer refuses two entries with equivalent names.
    #[test]
    fn r0_36_export_names_compare_nfc_and_nfd_as_the_same_file() -> Result<(), String> {
        let nfc = "Caf\u{e9}";
        let nfd = "Cafe\u{301}";
        assert_ne!(nfc, nfd);
        assert_eq!(super::export_name_collision_key(nfc), super::export_name_collision_key(nfd));
        assert_eq!(super::export_name_collision_key("CAF\u{c9}"), super::export_name_collision_key(nfd));

        let dir = fresh_test_dir("export-nfc-nfd")?;
        let confined = curvebook_platform::ConfinedDir::open_ambient(&dir).map_err(|e| e.to_string())?;
        let plan = super::plan_all_tables_export_names_in_dir(
            &confined,
            vec![(SheetId::new("n1"), String::from(nfc)), (SheetId::new("n2"), String::from(nfd))],
            "csv",
            false,
        )?;
        let names: Vec<String> = plan.iter().map(|(_, n)| n.clone()).collect();
        assert_eq!(names, vec![format!("{nfc}.csv"), format!("{nfd}-2.csv")]);

        let entries = vec![(dir.join(format!("{nfc}.csv")), b"1\n".to_vec()), (dir.join(format!("{nfd}.csv")), b"2\n".to_vec())];
        let err = super::write_staged_export_batch_with_hook(&dir, &entries, |_| Ok(())).expect_err("equivalent names must be refused");
        assert!(err.to_string().contains("same file name"), "{err}");
        assert!(sorted_dir_names(&dir)?.is_empty(), "nothing may be written when names collide");
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn r20_22_zoom_shortcut_targets_canvas_only_on_graph_or_layout_unless_custom() -> Result<(), String> {
        let mut doc = ProjectDocument::new("Zoom Routing").map_err(|e| e.to_string())?;
        let ds = DataSheet::new(
            "ds-1",
            "Table",
            TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2).map_err(|e| e.to_string())?),
        )
        .map_err(|e| e.to_string())?;
        let graph = GraphSheet::new_uninitialized_for_data("g-1", &ds).map_err(|e| e.to_string())?;
        doc.add_data_sheet(ds).map_err(|e| e.to_string())?;
        doc.add_graph_sheet(graph).map_err(|e| e.to_string())?;
        doc.active_sheet_id = Some(SheetId::new("ds-1"));

        let mut app = curvebook_ui_egui::UiApp::from_session(Session::from_document(doc));
        let cmd_mods = curvebook_ui_egui::KeyModifiers { meta: true, ..Default::default() };
        assert_eq!(super::match_routed_desktop_shortcut(&app, "=", cmd_mods), None);
        assert_eq!(super::match_routed_desktop_shortcut(&app, "-", cmd_mods), None);

        app.execute_command("sheet.select", json!({ "sheet_id": "g-1" })).map_err(|e| e.to_string())?;
        assert_eq!(super::match_routed_desktop_shortcut(&app, "=", cmd_mods).as_deref(), Some("ui.zoom.in"));
        assert_eq!(super::match_routed_desktop_shortcut(&app, "-", cmd_mods).as_deref(), Some("ui.zoom.out"));

        app.execute_command("sheet.select", json!({ "sheet_id": "ds-1" })).map_err(|e| e.to_string())?;
        app.shortcuts.set_shortcut("ui.zoom.in", "Alt+=")?;
        assert_eq!(
            super::match_routed_desktop_shortcut(&app, "=", curvebook_ui_egui::KeyModifiers { alt: true, ..Default::default() }).as_deref(),
            Some("ui.zoom.in")
        );
        Ok(())
    }

    #[test]
    fn n13_3_delta_ui_5_sort_rows_and_pzfx_opener_guards() -> Result<(), String> {
        let mut doc = ProjectDocument::new("Host Guards").map_err(|e| e.to_string())?;
        let ds = DataSheet::new(
            "ds-1",
            "Table",
            TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 3).map_err(|e| e.to_string())?),
        )
        .map_err(|e| e.to_string())?;
        let graph = GraphSheet::new_uninitialized_for_data("g-1", &ds).map_err(|e| e.to_string())?;
        doc.add_data_sheet(ds).map_err(|e| e.to_string())?;
        doc.add_graph_sheet(graph).map_err(|e| e.to_string())?;
        doc.active_sheet_id = Some(SheetId::new("g-1"));

        let mut rt = DesktopHostRuntime::new(DesktopHostConfig::default());
        rt.set_file_dialog_adapter(std::sync::Arc::new(super::StubNativeFileDialogAdapter::new()));
        let wid = rt.open_window_with_session(Session::from_document(doc), ViewportMetrics::new(1280.0, 800.0, 1.0), false)?;

        let sort_err = rt
            .dispatch(DesktopHostEvent::MenuAction { window_id: wid, command_id: String::from("table.sortRows") })
            .expect_err("table.sortRows must reject non-Data active sheet");
        assert!(sort_err.to_string().contains("Select a Data table first"), "unexpected error: {sort_err}");

        rt.window_mut(wid)?.app.canvas_dialogs.active_dialog =
            curvebook_ui_egui::dialogs_canvas::ActiveDialog::ExportFigure { sheet_id: SheetId::new("g-1") };
        let pzfx_err = rt
            .dispatch_native_file_command(wid, "ui.export.pzfx.open")
            .expect_err("ui.export.pzfx.open must be blocked when another modal is active");
        assert!(pzfx_err.to_string().contains("Close the active dialog"), "unexpected error: {pzfx_err}");
        Ok(())
    }

    #[test]
    fn r16_24_pin_event_script_deserializes_all_desktop_host_event_variants() -> Result<(), String> {
        let script_jsonl = [
            r#"{"WindowOpened":{"initial_file":null,"viewport":{"logical_width":1280.0,"logical_height":800.0,"scale_factor":1.0}}}"#,
            r#"{"WindowCloseRequested":{"window_id":1,"force":false}}"#,
            r#"{"WindowFocused":{"window_id":1}}"#,
            r#"{"Resized":{"window_id":1,"width_px":1024,"height_px":768}}"#,
            r#"{"ScaleFactorChanged":{"window_id":1,"scale_factor":2.0}}"#,
            r#"{"FileHovered":{"window_id":1,"paths":["/tmp/sample.csv"]}}"#,
            r#"{"FileHoverCancelled":{"window_id":1}}"#,
            r#"{"FileDropped":{"window_id":1,"path":"/tmp/sample.csv"}}"#,
            r#"{"MenuAction":{"window_id":1,"command_id":"edit.undo"}}"#,
            r#"{"ClipboardCopy":{"window_id":1}}"#,
            r#"{"ClipboardPaste":{"window_id":1,"text_override":"1\t2\n"}}"#,
            r#"{"AnimationTick":{"dt_sec":0.016}}"#,
            r#"{"RedrawRequested":{"window_id":1}}"#,
        ];

        let mut parsed = Vec::with_capacity(script_jsonl.len());
        for line in script_jsonl {
            let ev: DesktopHostEvent = serde_json::from_str(line).map_err(|e| format!("failed to deserialize `{line}`: {e}"))?;
            let roundtrip_json = serde_json::to_string(&ev).map_err(|e| e.to_string())?;
            let roundtrip: DesktopHostEvent = serde_json::from_str(&roundtrip_json).map_err(|e| e.to_string())?;
            assert_eq!(ev, roundtrip);
            parsed.push(ev);
        }

        assert!(parsed.iter().any(|e| matches!(e, DesktopHostEvent::WindowOpened { .. })));
        assert!(parsed.iter().any(|e| matches!(e, DesktopHostEvent::WindowFocused { .. })));
        assert!(parsed.iter().any(|e| matches!(e, DesktopHostEvent::AnimationTick { dt_sec } if (*dt_sec - 0.016).abs() < 1e-12)));
        assert!(parsed.iter().any(|e| matches!(e, DesktopHostEvent::RedrawRequested { .. })));

        // Pin that AnimationTick still dispatches cleanly through DesktopHostRuntime.
        let mut rt = DesktopHostRuntime::new(DesktopHostConfig::default());
        let _wid = rt.open_window(None, ViewportMetrics::new(1024.0, 640.0, 1.0))?;
        let out = rt.dispatch(DesktopHostEvent::AnimationTick { dt_sec: 0.016 })?;
        assert_eq!(out.action, "animation.idle");
        assert!(!out.handled);
        Ok(())
    }

    #[test]
    fn r16_22_desktop_execute_typed_and_journal_matches_wire_bookkeeping() -> Result<(), Box<dyn std::error::Error>> {
        use curvebook_engine::EngineCommand;
        use curvebook_engine::cmd::{project, sheet, table};

        let base = std::env::temp_dir().join(format!("cb-desktop-r16-22-parity-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let dir_wire = base.join("wire");
        let dir_typed = base.join("typed");
        std::fs::create_dir_all(&dir_wire)?;
        std::fs::create_dir_all(&dir_typed)?;
        let cfg_wire = DesktopHostConfig { recovery_root: Some(dir_wire.join("recovery")), ..Default::default() };
        let cfg_typed = DesktopHostConfig { recovery_root: Some(dir_typed.join("recovery")), ..Default::default() };

        let mut rt_wire = DesktopHostRuntime::new(cfg_wire);
        let mut rt_typed = DesktopHostRuntime::new(cfg_typed);
        let wid_w = rt_wire.open_window(None, ViewportMetrics::new(1024.0, 640.0, 1.0))?;
        let wid_t = rt_typed.open_window(None, ViewportMetrics::new(1024.0, 640.0, 1.0))?;

        let win_w = rt_wire.window_mut(wid_w)?;
        let win_t = rt_typed.window_mut(wid_t)?;

        win_w.execute_and_journal(
            "sheet.createData",
            json!({ "sheet_id": "d1", "title": "Parity", "kind": "column", "rows": 3, "cols": 1, "auto_graph": false }),
        )?;
        win_t.execute_typed_and_journal(EngineCommand::SheetCreateData(sheet::CreateDataParams {
            sheet_id: Some(String::from("d1")),
            title: Some(String::from("Parity")),
            kind: Some(String::from("column")),
            rows: Some(3),
            cols: Some(1),
            auto_graph: Some(false),
            ..Default::default()
        }))?;

        win_w.execute_and_journal("table.setCell", json!({ "sheet_id": "d1", "row": 0, "col": 0, "value": 12.5 }))?;
        win_t.execute_typed_and_journal(EngineCommand::TableSetCell(table::SetCellParams {
            sheet_id: String::from("d1"),
            coord: table::CoordInput { coord: None, row: Some(0), col: Some(0), subcol: None },
            cell: table::CellPayloadFields { value: json!(12.5), decimal_separator: None, parse_asterisk_exclusion: None, excluded: None },
        }))?;

        assert_eq!(win_t.dirty_commands(), win_w.dirty_commands());
        assert_eq!(win_t.app().mutation_seq(), win_w.app().mutation_seq());
        assert_eq!(win_t.app().document().total_sheet_count(), win_w.app().document().total_sheet_count());
        assert_eq!(win_t.app().session().is_dirty(), win_w.app().session().is_dirty());

        let save_w = dir_wire.join("saved.curvebook");
        let save_t = dir_typed.join("saved.curvebook");
        win_w.execute_and_journal("project.save", json!({ "path": save_w.to_string_lossy() }))?;
        win_t.execute_typed_and_journal(EngineCommand::ProjectSave(project::SaveProjectParams {
            path: Some(save_t.to_string_lossy().into_owned()),
            ..Default::default()
        }))?;

        assert!(win_w.dirty_commands().is_empty());
        assert!(win_t.dirty_commands().is_empty());
        assert!(!win_w.app().session().is_dirty());
        assert!(!win_t.app().session().is_dirty());
        assert_eq!(win_t.app().recent_items().files.len(), win_w.app().recent_items().files.len());
        let _ = std::fs::remove_dir_all(&base);
        Ok(())
    }
}

#[cfg(test)]
mod sheet_delete_confirm_tests {
    use curvebook_doc::SheetId;
    use curvebook_engine::Session;
    use curvebook_ui_egui::interaction::ViewportMetrics;
    use serde_json::json;

    use super::{DesktopHostConfig, DesktopHostEvent, DesktopHostRuntime};

    #[test]
    fn native_menu_sheet_delete_routes_through_confirmation_opener() -> Result<(), String> {
        let mut rt = DesktopHostRuntime::new(DesktopHostConfig::default());
        let wid = rt.open_window_with_session(Session::new(), ViewportMetrics::new(1280.0, 800.0, 1.0), false)?;
        rt.window_mut(wid)?
            .app
            .execute_command(
                "sheet.createData",
                json!({ "sheet_id": "ds-1", "title": "Table 1", "kind": "column", "cols": 1, "rows": 2, "auto_family": true }),
            )
            .map_err(|e| e.to_string())?;
        rt.window_mut(wid)?
            .app
            .execute_command(
                "sheet.createData",
                json!({ "sheet_id": "ds-leaf", "title": "Leaf", "kind": "column", "cols": 1, "rows": 2, "auto_family": false, "auto_graph": false }),
            )
            .map_err(|e| e.to_string())?;
        rt.window_mut(wid)?.app.execute_command("sheet.select", json!({ "sheet_id": "ds-1" })).map_err(|e| e.to_string())?;

        let route = super::resolve_desktop_command_route(&rt.window(wid)?.app, None, "sheet.delete")?;
        assert_eq!(
            route,
            super::DesktopCommandRoute::UiDialogOpener {
                kind: super::DesktopDialogOpener::DeleteSheetConfirm,
                target_sheet_id: Some(String::from("ds-1")),
                query: None,
            }
        );

        // Dispatching native MenuAction for a sheet with dependents opens the confirmation modal without mutating the doc.
        let outcome = rt.dispatch(DesktopHostEvent::MenuAction { window_id: wid, command_id: String::from("sheet.delete") })?;
        assert!(outcome.handled);
        assert!(rt.window(wid)?.app.egui_views.leading_dock.delete_confirm.is_some());
        assert!(rt.window(wid)?.app.document().data_sheet(&SheetId::new("ds-1")).is_some());

        // Clear modal, switch to leaf sheet, and verify leaf sheets execute immediately with full Undo (I4.5).
        rt.window_mut(wid)?.app.egui_views.leading_dock.delete_confirm = None;
        rt.window_mut(wid)?.app.execute_command("sheet.select", json!({ "sheet_id": "ds-leaf" })).map_err(|e| e.to_string())?;
        let leaf_out = rt.dispatch(DesktopHostEvent::MenuAction { window_id: wid, command_id: String::from("sheet.delete") })?;
        assert!(leaf_out.handled);
        assert!(rt.window(wid)?.app.egui_views.leading_dock.delete_confirm.is_none());
        assert!(rt.window(wid)?.app.document().data_sheet(&SheetId::new("ds-leaf")).is_none());
        let undo_out = rt.dispatch(DesktopHostEvent::MenuAction { window_id: wid, command_id: String::from("edit.undo") })?;
        assert!(undo_out.handled);
        assert!(rt.window(wid)?.app.document().data_sheet(&SheetId::new("ds-leaf")).is_some());

        // With no active sheet (even while ds-1 still exists), native route refuses rather than falling back.
        let mut no_active_doc = rt.window(wid)?.app.document().clone();
        no_active_doc.active_sheet_id = None;
        *rt.window_mut(wid)?.app.session_mut() = Session::from_document(no_active_doc);
        let err = super::resolve_desktop_command_route(&rt.window(wid)?.app, None, "sheet.delete")
            .expect_err("sheet.delete must refuse when active_sheet_id is None");
        assert!(err.contains("no active sheet"), "unexpected error: {err}");
        Ok(())
    }

    #[test]
    fn desktop_host_routes_export_pptx_and_docx_through_save_dialog() -> Result<(), String> {
        use std::sync::Arc;

        use curvebook_doc::{ColumnDesignHint, ColumnTable, DataSheet, GraphSheet, ProjectDocument, SheetId, TableArchetype};
        use curvebook_ui_egui::os_integration::NativeFileDialogKind;

        let temp_dir = std::env::temp_dir().join(format!("cb_desktop_office_export_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&temp_dir);
        let pptx_path = temp_dir.join("deck.pptx");
        let docx_path = temp_dir.join("manuscript.docx");

        let mut doc = ProjectDocument::default();
        let mut table = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 3).map_err(|e| e.to_string())?;
        table.data_sets[0].cells[0][0] = curvebook_doc::Cell::number(1.0);
        table.data_sets[0].cells[1][0] = curvebook_doc::Cell::number(2.0);
        table.data_sets[1].cells[0][0] = curvebook_doc::Cell::number(4.0);
        table.data_sets[1].cells[1][0] = curvebook_doc::Cell::number(5.0);
        let ds = DataSheet::new(SheetId::new("d-1"), "Data", TableArchetype::Column(table)).map_err(|e| e.to_string())?;
        let graph = GraphSheet::new_uninitialized_for_data("g-1", &ds).map_err(|e| e.to_string())?;
        doc.add_data_sheet(ds).map_err(|e| e.to_string())?;
        doc.add_graph_sheet(graph).map_err(|e| e.to_string())?;
        doc.active_sheet_id = Some(SheetId::new("g-1"));

        let adapter = Arc::new(super::StubNativeFileDialogAdapter::new());
        adapter.push_response("export.pptx", Some(pptx_path.clone()));
        adapter.push_response("export.docx", Some(docx_path.clone()));

        let mut rt = DesktopHostRuntime::new(DesktopHostConfig::default());
        rt.set_file_dialog_adapter(adapter.clone());
        let wid = rt.open_window_with_session(Session::from_document(doc), ViewportMetrics::new(1280.0, 800.0, 1.0), false)?;

        assert!(super::menu_action_triggers_native_file_dialog("export.pptx"));
        assert!(super::menu_action_triggers_native_file_dialog("export.docx"));

        let pptx_out = rt
            .dispatch_native_file_command_with_params(
                wid,
                "export.pptx",
                &json!({ "sheet_ids": ["g-1"], "slide_size": "16:9", "include_titles": true, "vector_format": "svg" }),
            )?
            .ok_or("expected handled export.pptx outcome")?;
        assert!(pptx_out.handled);
        let pptx_bytes = std::fs::read(&pptx_path).map_err(|e| format!("read pptx: {e}"))?;
        assert!(pptx_bytes.starts_with(b"PK\x03\x04"), "exported .pptx must be a valid ZIP archive");

        let docx_out = rt
            .dispatch_native_file_command_with_params(
                wid,
                "export.docx",
                &json!({ "figure_sheet_ids": ["g-1"], "result_sheet_ids": [], "include_methods": false, "title": "Study" }),
            )?
            .ok_or("expected handled export.docx outcome")?;
        assert!(docx_out.handled);
        let docx_bytes = std::fs::read(&docx_path).map_err(|e| format!("read docx: {e}"))?;
        assert!(docx_bytes.starts_with(b"PK\x03\x04"), "exported .docx must be a valid ZIP archive");

        let reqs = adapter.requests();
        assert_eq!(reqs.len(), 2);
        assert_eq!(reqs[0].kind, NativeFileDialogKind::SaveFile);
        assert_eq!(reqs[0].extensions, vec![String::from("pptx")]);
        assert_eq!(reqs[1].kind, NativeFileDialogKind::SaveFile);
        assert_eq!(reqs[1].extensions, vec![String::from("docx")]);

        let _ = std::fs::remove_dir_all(&temp_dir);
        Ok(())
    }

    #[test]
    fn remove_confined_export_backups_deletes_existing_and_reports_missing() -> Result<(), String> {
        let temp_dir = std::env::temp_dir().join(format!("cb_remove_backups_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&temp_dir);
        std::fs::create_dir_all(&temp_dir).map_err(|e| e.to_string())?;
        let backup_path = temp_dir.join(".cb-export-bak.1.tmp");
        std::fs::write(&backup_path, b"old-data").map_err(|e| e.to_string())?;

        let confined = curvebook_platform::ConfinedDir::open_ambient(&temp_dir).map_err(|e| e.to_string())?;
        let mut backups = vec![Some(String::from(".cb-export-bak.1.tmp")), None];
        let problems = super::file_ops::remove_confined_export_backups(&confined, &mut backups);
        assert!(problems.is_empty(), "expected no cleanup problems, got {problems:?}");
        assert!(backups.iter().all(Option::is_none));
        assert!(!backup_path.exists());

        let mut missing = vec![Some(String::from(".cb-export-bak.missing.tmp"))];
        let missing_problems = super::file_ops::remove_confined_export_backups(&confined, &mut missing);
        assert_eq!(missing_problems.len(), 1);
        assert!(missing_problems[0].contains(".cb-export-bak.missing.tmp"));

        let _ = std::fs::remove_dir_all(&temp_dir);
        Ok(())
    }

    #[test]
    fn canonicalize_or_abs_resolves_existing_and_relative_nonexistent_paths() -> Result<(), String> {
        let temp_dir = std::env::temp_dir().join(format!("cb_canon_or_abs_{}", std::process::id()));
        std::fs::create_dir_all(&temp_dir).map_err(|e| e.to_string())?;

        let existing = super::runtime_events::canonicalize_or_abs(&temp_dir).ok_or("expected Some for existing dir")?;
        assert!(existing.is_absolute());

        let missing = super::runtime_events::canonicalize_or_abs(std::path::Path::new("cb_relative_nonexistent_probe"))
            .ok_or("expected Some fallback via std::path::absolute")?;
        assert!(missing.is_absolute());
        assert!(missing.ends_with("cb_relative_nonexistent_probe"));

        let _ = std::fs::remove_dir_all(&temp_dir);
        Ok(())
    }

    #[test]
    fn session_file_identity_readonly_method_and_save_path_helpers() -> Result<(), String> {
        let temp_dir = std::env::temp_dir().join(format!("cb_session_helpers_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&temp_dir);
        std::fs::create_dir_all(&temp_dir).map_err(|e| e.to_string())?;
        let file_path = temp_dir.join("sample.cbk");
        std::fs::write(&file_path, b"probe").map_err(|e| e.to_string())?;

        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let meta = std::fs::metadata(&file_path).map_err(|e| e.to_string())?;
            let id = super::session::file_identity_for_path(&file_path).ok_or("expected Some FileIdentity on unix")?;
            assert_eq!(id.dev, meta.dev());
            assert_eq!(id.ino, meta.ino());
            assert_ne!(id.ino, 0);
        }
        assert!(super::session::file_identity_for_path(&temp_dir.join("missing.cbk")).is_none());

        assert!(super::session::is_readonly_control_method("app.quit"));
        assert!(super::session::is_readonly_control_method("ping"));
        assert!(super::session::is_readonly_control_method("ui.state"));
        assert!(!super::session::is_readonly_control_method("command.execute"));
        assert!(!super::session::is_readonly_control_method("project.save"));

        assert_eq!(
            super::session::extract_project_save_path(&json!({ "path": "  /tmp/study.cbk  " })),
            Some(std::path::PathBuf::from("/tmp/study.cbk"))
        );
        assert_eq!(super::session::extract_project_save_path(&json!({ "filePath": "/tmp/alt.cbk" })), Some(std::path::PathBuf::from("/tmp/alt.cbk")));
        assert_eq!(super::session::extract_project_save_path(&json!({ "path": "   " })), None);
        assert_eq!(super::session::extract_project_save_path(&json!({})), None);

        let _ = std::fs::remove_dir_all(&temp_dir);
        Ok(())
    }

    #[test]
    fn sync_journal_document_path_updates_cached_identity_and_recovery_lease() -> Result<(), String> {
        use curvebook_format::{DirectoryJournalBackend, JournalBackend, canonicalize_document_path_string};

        let temp_dir = std::env::temp_dir().join(format!("cb_sync_journal_doc_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&temp_dir);
        let recovery_root = temp_dir.join("recovery");
        std::fs::create_dir_all(&recovery_root).map_err(|e| e.to_string())?;
        let doc_path = temp_dir.join("experiment.cbk");
        std::fs::write(&doc_path, b"placeholder").map_err(|e| e.to_string())?;

        let cfg = DesktopHostConfig { recovery_root: Some(recovery_root), ..DesktopHostConfig::default() };
        let mut rt = DesktopHostRuntime::new(cfg);
        let wid = rt.open_window_with_session(Session::new(), ViewportMetrics::new(1280.0, 800.0, 1.0), true)?;

        let win = rt.window_mut(wid)?;
        let recovery_dir = win.recovery_dir().ok_or("expected attached recovery dir")?.to_path_buf();
        win.app_mut().session_mut().set_file_path(Some(doc_path.clone()), true);
        win.sync_journal_document_path();

        assert_eq!(win.cached_file_path.as_deref(), Some(doc_path.as_path()));
        let backend = DirectoryJournalBackend::open_dir(&recovery_dir).map_err(|e| e.to_string())?;
        let lease = backend.read_lease().map_err(|e| e.to_string())?.ok_or("expected active lease")?;
        let expected_doc_path = canonicalize_document_path_string(&doc_path);
        assert_eq!(lease.document_path.as_deref(), Some(expected_doc_path.as_str()));

        let _ = rt.close_clean_windows_force();
        let _ = std::fs::remove_dir_all(&temp_dir);
        Ok(())
    }

    use super::{NATIVE_EXPORT_SPECS, classify_and_load_path, menu_action_triggers_native_file_dialog, native_export_spec_for_command};

    #[test]
    fn extensionless_file_reports_clear_missing_extension_message() {
        let err = match classify_and_load_path(std::path::Path::new("/tmp/readme_without_extension")) {
            Ok(_) => panic!("expected extensionless path to fail"),
            Err(err) => err,
        };
        let msg = err.to_string();
        assert!(msg.contains("has no file extension"), "unexpected error: {msg}");
        assert!(!msg.contains("`.`"), "must not format empty extension as `.`: {msg}");
    }

    #[test]
    fn native_export_spec_table_unifies_routing_and_decoupled_reveal_flag() {
        for spec in NATIVE_EXPORT_SPECS {
            for &cmd_id in std::iter::once(&spec.command).chain(spec.aliases.iter()) {
                assert!(native_export_spec_for_command(cmd_id).is_some(), "spec lookup missing `{cmd_id}`");
                assert!(menu_action_triggers_native_file_dialog(cmd_id), "dialog trigger missing `{cmd_id}`");
                assert!(DesktopHostRuntime::is_native_export_command(cmd_id), "runtime export check missing `{cmd_id}`");
            }
        }

        // CB-370 / CB-299 decoupling: OOXML exports stay covered by `is_figure_export_command`
        // for UI export-warning banners, but must NOT trigger Export Figure's `reveal_in_folder`.
        for ooxml in ["export.pptx", "export.docx"] {
            let spec = native_export_spec_for_command(ooxml).expect("ooxml spec registered");
            assert!(spec.target_kind.is_none());
            assert!(!spec.reveal_in_folder, "`{ooxml}` must not set reveal_in_folder");
            assert!(curvebook_ui_egui::is_figure_export_command(ooxml), "`{ooxml}` must remain true in CB-299 is_figure_export_command");
        }
        for fig in [
            "export.svg",
            "export.pdf",
            "export.png",
            "export.tiff",
            "export.jpg",
            "graph.exportSvg",
            "graph.exportPdf",
            "graph.exportPng",
            "graph.exportEmf",
            "layout.exportEmf",
        ] {
            assert!(native_export_spec_for_command(fig).is_some_and(|s| s.reveal_in_folder), "figure export `{fig}` must set reveal_in_folder");
        }
        for non_fig in ["table.exportCsv", "analysis.exportJson", "analysis.exportCsv", "result.generateReport"] {
            assert!(
                native_export_spec_for_command(non_fig).is_some_and(|s| !s.reveal_in_folder),
                "non-figure export `{non_fig}` must not set reveal_in_folder"
            );
        }
    }

    #[test]
    fn export_and_save_as_dialogs_suggest_sheet_title_and_current_project_name() -> Result<(), Box<dyn std::error::Error>> {
        use crate::desktop_host::{NativeFileDialogAdapter, StubNativeFileDialogAdapter};
        use curvebook_doc::{ColumnDesignHint, ColumnTable, DataSheet, GraphSheet, ProjectDocument, SheetId, TableArchetype};
        use curvebook_engine::Session;
        use curvebook_ui_egui::interaction::ViewportMetrics;
        use serde_json::json;
        use std::sync::Arc;

        let dir = std::env::temp_dir().join(format!("cb-wave3-names-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir)?;

        let mut doc = ProjectDocument::new("Kinase Assay")?;
        let col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 2)?;
        let ds = DataSheet::new("ds-1", "Raw Readings", TableArchetype::Column(col))?;
        let mut g1 = GraphSheet::new_uninitialized_for_data("g-1", &ds)?;
        g1.title = String::from("Dose Response A");
        let mut g2 = GraphSheet::new_uninitialized_for_data("g-2", &ds)?;
        g2.title = String::from("IC50 Summary / B");
        doc.add_data_sheet(ds)?;
        doc.add_graph_sheet(g1)?;
        doc.add_graph_sheet(g2)?;
        doc.active_sheet_id = Some(SheetId::from("g-1"));

        let vp = ViewportMetrics::new(1024.0, 720.0, 1.0);
        let mut rt = DesktopHostRuntime::new(DesktopHostConfig::default());
        let adapter = Arc::new(StubNativeFileDialogAdapter::new());
        rt.set_file_dialog_adapter(Arc::clone(&adapter) as Arc<dyn NativeFileDialogAdapter>);
        let wid = rt.open_window_with_session(Session::from_document(doc), vp, false)?;

        // CB-1875: Exporting two different graphs suggests distinct sheet-derived filenames.
        let _ = rt.dispatch_native_file_command_with_params(wid, "export.svg", &json!({ "sheet_id": "g-1" }))?;
        let _ = rt.dispatch_native_file_command_with_params(wid, "export.svg", &json!({ "sheet_id": "g-2" }))?;
        let reqs = adapter.requests();
        assert_eq!(reqs.len(), 2);
        assert_eq!(reqs[0].default_file_name.as_deref(), Some("Dose_Response_A.svg"));
        assert_eq!(reqs[1].default_file_name.as_deref(), Some("IC50_Summary_B.svg"));

        // CB-1973: Unsaved named project suggests `<Title>.curvebook`, and once saved suggests the saved filename.
        adapter.clear();
        let saved_path = dir.join("cohort_2026.curvebook");
        adapter.push_response("project.saveAs", Some(saved_path.clone()));
        let _ = rt.dispatch_native_file_command(wid, "project.saveAs")?;
        let _ = rt.dispatch_native_file_command(wid, "project.saveAs")?;
        let save_reqs = adapter.requests();
        assert_eq!(save_reqs.len(), 2);
        assert_eq!(save_reqs[0].default_file_name.as_deref(), Some("Kinase_Assay.curvebook"));
        assert_eq!(save_reqs[1].default_file_name.as_deref(), Some("cohort_2026.curvebook"));

        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn dropping_or_new_window_opening_an_already_open_file_focuses_existing_window() -> Result<(), Box<dyn std::error::Error>> {
        use curvebook_doc::{ColumnDesignHint, ColumnTable, DataSheet, ProjectDocument, TableArchetype};
        use curvebook_engine::Session;
        use curvebook_ui_egui::interaction::ViewportMetrics;
        use serde_json::json;
        let dir = std::env::temp_dir().join(format!("cb-wave3-dedup-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir)?;

        let proj_path = dir.join("shared.curvebook");
        let mut doc = ProjectDocument::new("Shared Study")?;
        let col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2)?;
        doc.add_data_sheet(DataSheet::new("ds-1", "Data", TableArchetype::Column(col))?)?;
        curvebook_format::save_project_file(&proj_path, &doc)?;

        let vp = ViewportMetrics::new(1024.0, 720.0, 1.0);
        let mut rt = DesktopHostRuntime::new(DesktopHostConfig::default());
        let w1 = rt.open_window(Some(proj_path.clone()), vp)?;
        // Second window already has sheets so dropping a file would previously open ImportProjectMode.
        let mut doc2 = ProjectDocument::new("Other")?;
        doc2.add_data_sheet(DataSheet::new(
            "ds-2",
            "Other Data",
            TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2)?),
        )?)?;
        let w2 = rt.open_window_with_session(Session::from_document(doc2), vp, false)?;
        assert_eq!(rt.focused_window_id(), Some(w2));

        // CB-1969: Dropping already-open `shared.curvebook` onto w2 focuses w1 without opening a prompt or duplicate window.
        let drop_out = rt.dispatch(DesktopHostEvent::FileDropped { window_id: w2, path: proj_path.clone() })?;
        assert_eq!(drop_out.action, "file.focused_existing_window");
        assert_eq!(rt.focused_window_id(), Some(w1));
        assert_eq!(rt.window_count(), 2);

        // CB-1969: Opening `shared.curvebook` with `new_window: true` from w2 also focuses w1 instead of duplicating.
        let _ = rt.focus_window(w2)?;
        let new_win_out = rt
            .dispatch_native_file_command_with_params(w2, "project.open", &json!({ "path": proj_path.to_string_lossy(), "new_window": true }))?
            .ok_or("expected outcome")?;
        assert_eq!(new_win_out.action, "file.focused_existing_window");
        assert_eq!(rt.focused_window_id(), Some(w1));
        assert_eq!(rt.window_count(), 2);

        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn completed_save_succeeds_with_warning_when_recovery_checkpoint_fails() -> Result<(), Box<dyn std::error::Error>> {
        use curvebook_format::{
            CrashRecoveryJournal, FormatError, JournalBackend, JournalLockLease, JournalRecoveryWarning, MemoryJournalBackend, SnapshotPublishOutcome,
        };
        use curvebook_ui_egui::interaction::ViewportMetrics;
        use serde_json::json;

        struct SnapshotFailingBackend(MemoryJournalBackend);
        impl JournalBackend for SnapshotFailingBackend {
            fn acquire_lease(&mut self, lease: &JournalLockLease, now: u64) -> Result<Option<JournalLockLease>, FormatError> {
                self.0.acquire_lease(lease, now)
            }
            fn renew_lease(&mut self, lease: &JournalLockLease, now: u64) -> Result<(), FormatError> {
                self.0.renew_lease(lease, now)
            }
            fn release_lease(&mut self, owner: &str) -> Result<(), FormatError> {
                self.0.release_lease(owner)
            }
            fn read_lease(&self) -> Result<Option<JournalLockLease>, FormatError> {
                self.0.read_lease()
            }
            fn write_snapshot_atomic(&mut self, _bytes: &[u8]) -> Result<(), FormatError> {
                Err(FormatError::Io(String::from("simulated read-only recovery folder")))
            }
            fn write_snapshot_with_seq(&mut self, _bytes: &[u8], _seq: u64) -> Result<(), FormatError> {
                Err(FormatError::Io(String::from("simulated read-only recovery folder")))
            }
            fn write_snapshot_with_seq_outcome(&mut self, _bytes: &[u8], _seq: u64) -> Result<SnapshotPublishOutcome, FormatError> {
                Err(FormatError::Io(String::from("simulated read-only recovery folder")))
            }
            fn read_snapshot(&self) -> Result<Option<Vec<u8>>, FormatError> {
                self.0.read_snapshot()
            }
            fn read_snapshot_covered_seq(&self) -> Result<Option<u64>, FormatError> {
                self.0.read_snapshot_covered_seq()
            }
            fn read_snapshot_covered_seq_for(&self, snapshot_bytes: &[u8]) -> Result<Option<u64>, FormatError> {
                self.0.read_snapshot_covered_seq_for(snapshot_bytes)
            }
            fn clear_snapshot_covered_seq(&mut self) -> Result<(), FormatError> {
                self.0.clear_snapshot_covered_seq()
            }
            fn append_journal_line(&mut self, line: &str) -> Result<(), FormatError> {
                self.0.append_journal_line(line)
            }
            fn read_journal_bytes(&self) -> Result<Vec<u8>, FormatError> {
                self.0.read_journal_bytes()
            }
            fn open_journal_stream(&self, max_bytes: usize) -> Result<Option<Box<dyn std::io::BufRead + '_>>, FormatError> {
                self.0.open_journal_stream(max_bytes)
            }
            fn take_recovery_warnings(&mut self) -> Vec<JournalRecoveryWarning> {
                self.0.take_recovery_warnings()
            }
            fn replace_journal_bytes_atomic(&mut self, bytes: &[u8]) -> Result<(), FormatError> {
                self.0.replace_journal_bytes_atomic(bytes)
            }
            fn clear_journal(&mut self) -> Result<(), FormatError> {
                self.0.clear_journal()
            }
        }

        let dir = std::env::temp_dir().join(format!("cb-wave3-save-rec-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir)?;
        let out_path = dir.join("saved_ok.curvebook");

        let vp = ViewportMetrics::new(1024.0, 720.0, 1.0);
        let mut rt = DesktopHostRuntime::new(DesktopHostConfig::default());
        let wid = rt.open_window(None, vp)?;
        let (journal, _) = CrashRecoveryJournal::open_or_recover(SnapshotFailingBackend(MemoryJournalBackend::new()), "test-owner", 60_000, 1_000)?;
        {
            let win = rt.window_mut(wid)?;
            win.attach_recovery_journal(journal);
            win.execute_and_journal(
                "sheet.createData",
                json!({ "sheet_id": "ds-1", "title": "Saved Data", "kind": "column", "cols": 1, "rows": 2 }),
            )?;
        }

        // CB-1970: Save must succeed even when post-save recovery checkpoint fails, surfacing a warning instead.
        let save_out = rt.window_mut(wid)?.execute_and_journal("project.save", json!({ "path": out_path.to_string_lossy() }))?;
        assert!(out_path.exists(), "project file must exist on disk after save");
        assert!(!rt.window(wid)?.has_unsaved_changes(), "completed save must clear dirty state");
        assert!(
            save_out.warnings.iter().any(|w| w.contains("updating crash-recovery state failed")),
            "expected post-save recovery warning, got: {:?}",
            save_out.warnings
        );
        assert!(
            rt.window(wid)?.recovery_warnings().iter().any(|w| w.kind == "post_save_recovery_checkpoint_failed"),
            "window must record recovery warning"
        );
        let notice = rt.window(wid)?.app().canvas_dialogs.active_notice().ok_or("expected warning notice")?;
        assert_eq!(notice.severity, curvebook_ui_egui::NoticeSeverity::Warning);

        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn discarded_unsaved_window_and_cleanly_closed_secondary_window_do_not_resurrect_in_next_empty_window() -> Result<(), Box<dyn std::error::Error>>
    {
        use crate::desktop_host::CloseDisposition;
        use curvebook_doc::{ColumnDesignHint, ColumnTable, DataSheet, ProjectDocument, TableArchetype};
        use curvebook_ui_egui::interaction::ViewportMetrics;
        use serde_json::json;
        let dir = std::env::temp_dir().join(format!("cb-wave3-discard-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let rec_root = dir.join("recovery");
        std::fs::create_dir_all(&rec_root)?;
        let saved_file = dir.join("saved.curvebook");

        let vp = ViewportMetrics::new(1024.0, 720.0, 1.0);
        let mut rt = DesktopHostRuntime::new(DesktopHostConfig { recovery_root: Some(rec_root.clone()), ..DesktopHostConfig::default() });

        // 1. CB-1964: Create unsaved edits in window 1, discard them with force close ("Don't Save").
        let w1 = rt.open_window(None, vp)?;
        rt.window_mut(w1)?.execute_and_journal("sheet.createData", json!({ "sheet_id": "discarded-1", "title": "Discarded" }))?;
        assert!(rt.window(w1)?.has_unsaved_changes());
        let close1 = rt.dispatch(DesktopHostEvent::WindowCloseRequested { window_id: w1, force: true })?;
        assert_eq!(close1.close_disposition, Some(CloseDisposition::Closed));
        assert!(!rec_root.join(curvebook_format::SNAPSHOT_FILE_NAME).exists(), "discard close must remove recovery snapshot");

        // Reopening an empty window on the same recovery root must NOT resurrect discarded data.
        let mut rt2 = DesktopHostRuntime::new(DesktopHostConfig { recovery_root: Some(rec_root.clone()), ..DesktopHostConfig::default() });
        let w_fresh = rt2.open_window(None, vp)?;
        assert_eq!(rt2.window(w_fresh)?.app().document().total_sheet_count(), 0, "discarded edits must not reappear in next empty window");

        // 2. CB-1964: A saved project opened in window 2 and closed cleanly must not reappear in a later empty window 2.
        let mut saved_doc = ProjectDocument::new("Saved Secondary")?;
        saved_doc.add_data_sheet(DataSheet::new(
            "sec-1",
            "Secondary",
            TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2)?),
        )?)?;
        curvebook_format::save_project_file(&saved_file, &saved_doc)?;
        let w2 = rt2.open_window(Some(saved_file), vp)?;
        let close2 = rt2.dispatch(DesktopHostEvent::WindowCloseRequested { window_id: w2, force: false })?;
        assert_eq!(close2.close_disposition, Some(CloseDisposition::Closed));
        rt2.close_all_force()?;

        let mut rt3 = DesktopHostRuntime::new(DesktopHostConfig { recovery_root: Some(rec_root), ..DesktopHostConfig::default() });
        let _w3_1 = rt3.open_window(None, vp)?;
        let w3_2 = rt3.open_window(None, vp)?;
        assert_eq!(
            rt3.window(w3_2)?.app().document().total_sheet_count(),
            0,
            "second empty window must not inherit cleanly-closed prior window's project"
        );
        rt3.close_all_force()?;

        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    fn column_project(sheet_id: &str) -> Result<curvebook_doc::ProjectDocument, Box<dyn std::error::Error>> {
        use curvebook_doc::{ColumnDesignHint, ColumnTable, DataSheet, ProjectDocument, TableArchetype};
        let mut doc = ProjectDocument::new("Shared")?;
        doc.add_data_sheet(DataSheet::new(
            sheet_id,
            sheet_id,
            TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2)?),
        )?)?;
        Ok(doc)
    }

    #[test]
    fn reopening_an_open_file_that_changed_on_disk_reloads_it_or_asks() -> Result<(), Box<dyn std::error::Error>> {
        use curvebook_doc::SheetId;
        use curvebook_ui_egui::interaction::ViewportMetrics;
        use serde_json::json;
        let dir = std::env::temp_dir().join(format!("cb-reopen-changed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir)?;
        let path = dir.join("shared.curvebook");
        curvebook_format::save_project_file(&path, &column_project("first")?)?;

        let vp = ViewportMetrics::new(1024.0, 720.0, 1.0);
        let mut rt = DesktopHostRuntime::new(DesktopHostConfig::default());
        let win = rt.open_window(Some(path.clone()), vp)?;
        let has_sheet = |rt: &DesktopHostRuntime, id: &str| rt.window(win).is_ok_and(|w| w.app().document().data_sheet(&SheetId::from(id)).is_some());

        // No unsaved edits: every way of opening the file shows what is on disk now.
        for (round, sheet) in ["dropped", "opened", "os"].into_iter().enumerate() {
            curvebook_format::save_project_file(&path, &column_project(sheet)?)?;
            let _ = match round {
                0 => rt.dispatch(DesktopHostEvent::FileDropped { window_id: win, path: path.clone() })?,
                1 => rt
                    .dispatch_native_file_command_with_params(win, "project.open", &json!({ "path": path.to_string_lossy() }))?
                    .ok_or("expected outcome")?,
                _ => rt.handle_os_open_file(win, path.clone(), false)?,
            };
            assert!(has_sheet(&rt, sheet), "`{sheet}`: the window must show the file's current content");
            assert_eq!(rt.window_count(), 1);
            assert!(!rt.window(win)?.has_unsaved_changes());
        }

        // Unsaved edits are kept and the user is asked.
        rt.window_mut(win)?.execute_and_journal("sheet.createData", json!({ "sheet_id": "mine", "title": "Mine" }))?;
        curvebook_format::save_project_file(&path, &column_project("theirs")?)?;
        let _ = rt.dispatch(DesktopHostEvent::FileDropped { window_id: win, path: path.clone() })?;
        assert!(has_sheet(&rt, "mine") && !has_sheet(&rt, "theirs"));
        let dialog = &rt.window(win)?.app().canvas_dialogs.active_dialog;
        assert!(
            matches!(dialog, curvebook_ui_egui::dialogs_canvas::ActiveDialog::ImportProjectMode { .. }),
            "a changed file must raise the open prompt over unsaved edits: {dialog:?}"
        );
        assert_eq!(rt.window_count(), 1);

        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn forced_exit_keeps_unsaved_work_of_a_separate_instance_for_recovery() -> Result<(), Box<dyn std::error::Error>> {
        use curvebook_doc::SheetId;
        use curvebook_ui_egui::interaction::ViewportMetrics;
        use serde_json::json;
        let dir = std::env::temp_dir().join(format!("cb-forced-exit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir)?;
        let vp = ViewportMetrics::new(1024.0, 720.0, 1.0);
        let config = DesktopHostConfig { recovery_root: Some(dir.clone()), new_instance: true, ..DesktopHostConfig::default() };

        let mut rt = DesktopHostRuntime::new(config.clone());
        let dirty = rt.open_window(None, vp)?;
        let clean = rt.open_window(None, vp)?;
        let dirty_dir = rt.window(dirty)?.recovery_dir().ok_or("missing recovery dir")?.to_path_buf();
        let clean_dir = rt.window(clean)?.recovery_dir().ok_or("missing recovery dir")?.to_path_buf();
        rt.window_mut(dirty)?.execute_and_journal("sheet.createData", json!({ "sheet_id": "unsaved", "title": "Unsaved" }))?;
        rt.close_all_force()?;
        assert!(!clean_dir.exists(), "a window without unsaved work leaves nothing behind");
        assert!(dirty_dir.join(curvebook_format::SNAPSHOT_FILE_NAME).is_file(), "unsaved work must stay on disk");

        let mut next = DesktopHostRuntime::new(DesktopHostConfig { new_instance: false, ..config });
        let recovered = next.recover_window_from_dir(dirty_dir, vp, crate::desktop_host::current_epoch_ms())?;
        assert!(next.window(recovered)?.app().document().data_sheet(&SheetId::from("unsaved")).is_some());
        next.close_all_force()?;
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }
}
