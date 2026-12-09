#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! Regression tests for engine-level [`ExternalPathPolicy`] confinement (`R1-S12-01` / `R1-S07-02`).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use curvebook_doc::{
    CellCoord, CellValue, ErrorCode, ImportFilterSpec, ImportLinkSpec, ImportPlacementSpec, LinkSource, LinkedDataRegion, ProjectDocument,
    SheetCellRange, SheetId,
};
use curvebook_engine::{Caller, ExternalPathPolicy, PATH_PARAM_KEYS, Session};
use curvebook_format::zip::ZipWriter;
use curvebook_transform::{PlateGeometry, PlateMapTemplate, PlateWellRole};
use serde_json::json;

use super::common::{TempWorkspace, col_sheet, ok_cmd, session_with};

fn build_doc_with_external_link(external_path: &str) -> ProjectDocument {
    let mut builder = Session::from_document(ProjectDocument::new("Stored Link Doc").expect("doc"));
    builder.execute("sheet.createData", json!({ "sheet_id": "col-1", "title": "Target", "kind": "Column", "rows": 4, "cols": 1 })).expect("sheet");
    builder.execute("table.setCells", json!({ "sheet_id": "col-1", "edits": [{ "row": 0, "col": 0, "value": 42.0 }] })).expect("seed cell");
    let mut doc = builder.document().clone();
    let ds = doc.data_sheet_mut(&SheetId::new("col-1")).expect("col-1");
    ds.linked_regions.push(LinkedDataRegion {
        id: String::from("ext-link-1"),
        spec: ImportLinkSpec {
            source: LinkSource::ExternalDelimitedFile { path: external_path.to_owned(), delimiter: ',', decimal_separator: '.' },
            filter: ImportFilterSpec::default(),
            placement: ImportPlacementSpec::default(),
        },
        target_range: SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(1, 0, 0)),
        provenance_summary: String::from("stored external link"),
        owned_cells: None,
    });
    doc
}

#[test]
fn workdir_policy_blocks_stored_external_link_escapes_during_recalculate() {
    let ws = TempWorkspace::new("stored-link");
    let secret_csv = ws.outside.join("secret.csv");
    fs::write(&secret_csv, "999.0\n888.0\n").expect("write outside");

    let inside_csv = ws.workdir.join("nested").join("allowed.csv");
    fs::create_dir_all(inside_csv.parent().expect("parent")).expect("mkdir nested");
    fs::write(&inside_csv, "11.5\n22.5\n").expect("write inside");

    let policy = ExternalPathPolicy::workdir(&ws.workdir).expect("workdir policy");

    let mut escape_cases =
        vec![secret_csv.display().to_string(), String::from("../outside/secret.csv"), String::from("nested/../../outside/secret.csv")];

    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let sym_escape = ws.workdir.join("sym_secret.csv");
        symlink(&secret_csv, &sym_escape).expect("symlink escape");
        escape_cases.push(String::from("sym_secret.csv"));

        let dangling_sym = ws.workdir.join("dangling_escape.csv");
        symlink(ws.outside.join("never_existed.csv"), &dangling_sym).expect("dangling symlink");
        escape_cases.push(String::from("dangling_escape.csv"));
    }

    for bad_path in escape_cases {
        let doc = build_doc_with_external_link(&bad_path);
        let mut session = Session::from_document(doc).with_path_policy(policy.clone());
        let err =
            session.execute("project.recalculate", json!({ "include_external_links": true })).expect_err("must reject outside stored external link");
        assert_eq!(err.code, ErrorCode::PathEscape, "expected PathEscape for `{bad_path}`, got {err:?}");

        let val =
            session.document().data_sheet(&SheetId::new("col-1")).expect("col-1").archetype.data_cell(CellCoord::new(0, 0, 0)).map(|c| &c.value);
        assert_eq!(val, Some(&CellValue::Number(42.0)), "secret must not enter data cell for `{bad_path}`");

        // Excluding external links stays safe even when an external link exists on the sheet.
        session
            .execute("project.recalculate", json!({ "include_external_links": false }))
            .expect("recalculate with include_external_links=false should succeed");
    }

    // Valid relative path inside workdir stays inert until explicitly authorized, then updates cells.
    let ok_doc = build_doc_with_external_link("nested/allowed.csv");
    let mut ok_session = Session::from_document(ok_doc).with_path_policy(policy);
    let unauth_recalc = ok_session
        .execute("project.recalculate", json!({ "include_external_links": true }))
        .expect("unapproved inside link should remain inert with warning");
    assert_eq!(unauth_recalc.payload["refreshed_links"], json!(0));
    assert!(!unauth_recalc.warnings.is_empty(), "expected warning for unapproved external link");
    let still_cached =
        ok_session.document().data_sheet(&SheetId::new("col-1")).expect("col-1").archetype.data_cell(CellCoord::new(0, 0, 0)).map(|c| &c.value);
    assert_eq!(still_cached, Some(&CellValue::Number(42.0)));

    ok_session
        .execute("project.recalculate", json!({ "include_external_links": true, "authorized_external_paths": ["nested/allowed.csv"] }))
        .expect("authorized inside link");
    let updated =
        ok_session.document().data_sheet(&SheetId::new("col-1")).expect("col-1").archetype.data_cell(CellCoord::new(0, 0, 0)).map(|c| &c.value);
    assert_eq!(updated, Some(&CellValue::Number(11.5)));
}

#[test]
fn workdir_policy_guards_command_path_params_paste_link_spec_and_preserves_plate_map_template() {
    let ws = TempWorkspace::new("cmd-params");
    let secret_csv = ws.outside.join("secret.csv");
    fs::write(&secret_csv, "99.0\n").expect("write outside");
    let inside_csv = ws.workdir.join("data.csv");
    fs::write(&inside_csv, "7.0\n8.0\n").expect("write inside");

    let policy = ExternalPathPolicy::workdir(&ws.workdir).expect("workdir policy");
    let mut session = Session::from_document(ProjectDocument::new("Cmd Params").expect("doc")).with_path_policy(policy);
    session.execute("sheet.createData", json!({ "sheet_id": "col-1", "title": "Target", "kind": "Column", "rows": 4, "cols": 1 })).expect("sheet");

    // 1. table.pasteLink via `source_path` escape is rejected.
    let err =
        session.execute("table.pasteLink", json!({ "target_sheet_id": "col-1", "source_path": "../outside/secret.csv" })).expect_err("escape path");
    assert_eq!(err.code, ErrorCode::PathEscape);

    // 2. table.pasteLink via `link_spec.source.ExternalDelimitedFile.path` escape is rejected.
    let err_spec = session
        .execute(
            "table.pasteLink",
            json!({
                "target_sheet_id": "col-1",
                "link_spec": {
                    "source": {
                        "ExternalDelimitedFile": {
                            "path": secret_csv.display().to_string(),
                            "delimiter": ",",
                            "decimal_separator": "."
                        }
                    },
                    "filter": {
                        "row_window": null,
                        "col_window": null,
                        "decimate_every_k": null,
                        "unstack_group_column": null,
                        "parse_asterisk_exclusions": true
                    },
                    "placement": {
                        "mode": "Overwrite",
                        "anchor": { "row": 0, "col": 0, "subcol": 0 },
                        "propagate_title_header": false,
                        "skip_contiguous_blanks": false,
                        "transpose": false
                    }
                }
            }),
        )
        .expect_err("escape link_spec");
    assert_eq!(err_spec.code, ErrorCode::PathEscape);

    // 3. Relative path inside workdir succeeds for pasteLink, exportCsv, and project.save.
    session.execute("table.pasteLink", json!({ "target_sheet_id": "col-1", "source_path": "data.csv" })).expect("inside pasteLink");
    session.execute("table.exportCsv", json!({ "sheet_id": "col-1", "path": "exports/out.csv" })).expect("inside exportCsv");
    assert!(ws.workdir.join("exports/out.csv").exists());

    // 4. Write escapes fail even on export commands outside table/project modules.
    let save_err = session.execute("project.save", json!({ "path": "../outside/escape.curvebook" })).expect_err("save escape");
    assert_eq!(save_err.code, ErrorCode::PathEscape);
    assert!(!ws.outside.join("escape.curvebook").exists());

    let csv_err = session.execute("table.exportCsv", json!({ "sheet_id": "col-1", "path": "../outside/leak.csv" })).expect_err("exportCsv escape");
    assert_eq!(csv_err.code, ErrorCode::PathEscape);
    assert!(!ws.outside.join("leak.csv").exists());

    // 5. Non-path `template` parameter on `table.importPlateMap` remains accepted under Workdir policy.
    let mut roles = vec![PlateWellRole::Blank, PlateWellRole::PositiveControl, PlateWellRole::Excluded];
    roles.resize(96, PlateWellRole::Treatment { group_name: String::from("Drug"), dilution_x: 1.0, replicate: 1 });
    let tpl = PlateMapTemplate::from_wells("P96", PlateGeometry::Wells96, "Conc", roles).expect("tpl");
    session.execute("table.importPlateMap", json!({ "values": vec![1.0_f64; 96], "template": tpl })).expect("importPlateMap under Workdir");
}

#[test]
fn reject_external_policy_and_non_regular_file_guards() {
    let ws = TempWorkspace::new("reject-ext");
    let inside_csv = ws.workdir.join("inside.csv");
    fs::write(&inside_csv, "1.0\n2.0\n").expect("write inside");
    let subdir = ws.workdir.join("folder");
    fs::create_dir_all(&subdir).expect("mkdir folder");

    // 1. RejectExternal denies external file reads/writes and external link refreshes while allowing inline imports.
    let doc = build_doc_with_external_link(&inside_csv.display().to_string());
    let mut locked = Session::from_document(doc).with_path_policy(ExternalPathPolicy::RejectExternal);
    let recalc_err = locked
        .execute("project.recalculate", json!({ "include_external_links": true }))
        .expect_err("RejectExternal must refuse external link refresh");
    assert_eq!(recalc_err.code, ErrorCode::PathEscape);

    let import_err = locked
        .execute("table.importCsv", json!({ "path": inside_csv.display().to_string() }))
        .expect_err("RejectExternal must refuse external path read");
    assert_eq!(import_err.code, ErrorCode::PathEscape);

    locked.execute("table.importCsv", json!({ "csv": "X,Y\n1,2\n" })).expect("inline csv should still succeed");

    // AUD-02-18: external link created via table.pasteLink is blocked once policy switches to RejectExternal.
    let mut s_pl = session_with("PL", vec![col_sheet("col-1", "G", &[("A", &[1.0, 2.0])])]);
    ok_cmd(
        &mut s_pl,
        "table.pasteLink",
        json!({ "target_sheet_id": "col-1", "source_path": inside_csv.to_string_lossy(), "mode": "overwrite", "anchor": { "row": 0, "col": 0 } }),
    );
    s_pl.set_path_policy(ExternalPathPolicy::RejectExternal);
    assert_eq!(s_pl.execute("project.recalculate", json!({ "include_external_links": true })).unwrap_err().code, ErrorCode::PathEscape);

    // AUD-13-02: Caller::Ui enforces Workdir policy on outside CSV and XLSX imports.
    let (outside_csv, outside_xlsx) = (ws.outside.join("out.csv"), ws.outside.join("out.xlsx"));
    fs::write(&outside_csv, "X,Y\n1,2\n").unwrap();
    let mut zw = ZipWriter::new();
    zw.add_file("xl/workbook.xml", b"<workbook/>".to_vec()).unwrap();
    fs::write(&outside_xlsx, zw.finish().unwrap()).unwrap();
    let mut s_ui = Session::new().with_path_policy(ExternalPathPolicy::workdir(&ws.workdir).unwrap());
    let cancel = AtomicBool::new(false);
    assert_eq!(
        s_ui.execute_with_caller("table.importCsv", json!({ "path": outside_csv.to_string_lossy(), "link": false }), Caller::Ui, &cancel)
            .unwrap_err()
            .code,
        ErrorCode::PathEscape
    );
    assert_eq!(
        s_ui.execute_with_caller("table.importXlsx", json!({ "path": outside_xlsx.to_string_lossy() }), Caller::Ui, &cancel).unwrap_err().code,
        ErrorCode::PathEscape
    );

    // AUD-13-23: PATH_PARAM_KEYS covers all path keys and project.save / set_file_path preserve canonical path under Workdir.
    for k in ["dir", "directory", "destination_path", "unpacked_dir", "output_path"] {
        assert!(PATH_PARAM_KEYS.contains(&k), "PATH_PARAM_KEYS missing `{k}`");
    }
    let save_out = ok_cmd(&mut s_ui, "project.save", json!({ "path": "folder/saved.curvebook" }));
    let expected_canon = fs::canonicalize(ws.workdir.join("folder/saved.curvebook")).unwrap();
    assert_eq!(Path::new(save_out.payload["path"].as_str().unwrap()), expected_canon.as_path());
    assert_eq!(s_ui.file_path(), Some(expected_canon.as_path()));
    s_ui.set_file_path(Some(PathBuf::from("folder/saved.curvebook")), false);
    assert_eq!(s_ui.file_path(), Some(expected_canon.as_path()));

    // 2. Non-regular files (directories, /dev/null, FIFOs) are rejected without opening/blocking.
    let mut wd_session = Session::from_document(ProjectDocument::new("NonRegular").expect("doc"))
        .with_path_policy(ExternalPathPolicy::workdir(&ws.workdir).expect("workdir"));
    let dir_err = wd_session.execute("table.importCsv", json!({ "path": "folder" })).expect_err("directory as CSV");
    assert_eq!(dir_err.code, ErrorCode::BadInput);

    #[cfg(unix)]
    {
        let mut unconstrained = Session::from_document(ProjectDocument::new("UnconstrainedNonReg").expect("doc"));
        let dev_null = std::path::Path::new("/dev/null");
        if dev_null.exists() {
            let dev_err = unconstrained.execute("table.importCsv", json!({ "path": "/dev/null" })).expect_err("/dev/null rejected");
            assert_eq!(dev_err.code, ErrorCode::BadInput);
        }

        let fifo = ws.workdir.join("stream.csv");
        if let Ok(status) = std::process::Command::new("mkfifo").arg(&fifo).status()
            && status.success()
        {
            let fifo_err = wd_session.execute("table.importCsv", json!({ "path": "stream.csv" })).expect_err("FIFO rejected without hanging");
            assert_eq!(fifo_err.code, ErrorCode::BadInput);
        }
    }
}

#[cfg(unix)]
#[test]
fn workdir_policy_blocks_symlinked_user_equation_library_reads_and_writes() {
    use std::os::unix::fs::symlink;

    let ws = TempWorkspace::new("eqlib-symlink");
    let outside_existing = ws.outside.join("outside_eqs.json");
    let secret_store = json!({
        "schema_version": 1,
        "equations": [{
            "id": "leaked_outside_eq",
            "name": "Leaked Outside",
            "category": "User Equations",
            "description": "",
            "dsl_source": "Y = A * X + B",
            "param_names": ["A", "B"]
        }]
    })
    .to_string();
    fs::write(&outside_existing, &secret_store).expect("write outside store");

    // 1. Existing outside symlink at <workdir>/user_equations.json.
    let root_link = ws.workdir.join("user_equations.json");
    symlink(&outside_existing, &root_link).expect("symlink root store");

    let policy = ExternalPathPolicy::workdir(&ws.workdir).expect("workdir policy");
    let mut session = Session::from_document(ProjectDocument::new("EqLib Sym").expect("doc")).with_path_policy(policy);
    session.execute("sheet.createData", json!({ "sheet_id": "xy-1", "kind": "xy", "cols": 1, "rows": 3 })).expect("xy sheet");
    session
        .execute(
            "table.setCells",
            json!({ "sheet_id": "xy-1", "edits": [{ "row": 0, "col": 0, "value": 1.0 }, { "row": 1, "col": 0, "value": 2.0 }, { "row": 2, "col": 0, "value": 3.0 }] }),
        )
        .expect("seed xy");

    assert_eq!(session.execute("fit.listUserEquations", json!({})).expect_err("list must reject symlink").code, ErrorCode::PathEscape);
    assert_eq!(
        session.execute("fit.getUserEquation", json!({ "id": "leaked_outside_eq" })).expect_err("get must reject symlink").code,
        ErrorCode::PathEscape
    );
    assert_eq!(
        session
            .execute("fit.saveUserEquation", json!({ "id": "pwn_eq", "name": "Pwn", "dsl_source": "Y = A * X + B", "overwrite": true }),)
            .expect_err("save must reject symlink")
            .code,
        ErrorCode::PathEscape
    );
    assert_eq!(
        session.execute("fit.deleteUserEquation", json!({ "id": "leaked_outside_eq" })).expect_err("delete must reject symlink").code,
        ErrorCode::PathEscape
    );
    assert_eq!(
        session
            .execute("fit.cloneBuiltinEquation", json!({ "builtin_id": "straight_line", "new_id": "cl_esc", "save": true }))
            .expect_err("cloneBuiltinEquation must reject symlink")
            .code,
        ErrorCode::PathEscape
    );
    // `fit.run` must not resolve or leak an equation from the outside symlinked store.
    assert!(session.execute("fit.run", json!({ "source_sheet_id": "xy-1", "kind": "leaked_outside_eq" })).is_err());
    assert_eq!(fs::read_to_string(&outside_existing).expect("read outside"), secret_store, "outside file must remain untouched");

    // 2. Dangling outside symlink inside an explicit `dir` subdirectory inside workdir.
    let sub = ws.workdir.join("custom_dir");
    fs::create_dir_all(&sub).expect("mkdir sub");
    let outside_dangling = ws.outside.join("created_outside.json");
    symlink(&outside_dangling, sub.join("user_equations.json")).expect("symlink dangling");

    assert_eq!(
        session
            .execute(
                "fit.saveUserEquation",
                json!({ "id": "pwn_dangling", "name": "Pwn Dangling", "dsl_source": "Y = A * X + B", "dir": "custom_dir" }),
            )
            .expect_err("save via dir override must reject dangling symlink")
            .code,
        ErrorCode::PathEscape
    );
    assert!(!outside_dangling.exists(), "dangling symlink target outside workdir must never be created");
}

#[test]
fn fit_and_analysis_params_do_not_collide_with_path_keys_under_workdir_or_reject_external() {
    let ws = TempWorkspace::new("analysis-path-keys");
    let workdir_policy = ExternalPathPolicy::workdir(&ws.workdir).expect("workdir policy");

    for (label, policy) in [("workdir", workdir_policy), ("reject_external", ExternalPathPolicy::RejectExternal)] {
        let mut s = Session::from_document(ProjectDocument::new("Analysis Path Policy").expect("doc")).with_path_policy(policy);
        ok_cmd(
            &mut s,
            "sheet.createData",
            json!({
                "sheet_id": "xy-1",
                "title": "XY",
                "kind": "Xy",
                "cols": 1,
                "rows": 4,
                "x_mode": { "GeneratedSequence": { "start": 1.0, "step": 1.0, "progression": "Arithmetic" } }
            }),
        );
        ok_cmd(
            &mut s,
            "table.setCells",
            json!({ "sheet_id": "xy-1", "edits": [
                { "row": 0, "col": 0, "value": 2.0 },
                { "row": 1, "col": 0, "value": 4.0 },
                { "row": 2, "col": 0, "value": 6.0 },
                { "row": 3, "col": 0, "value": 8.0 }
            ] }),
        );
        ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "col-1", "title": "Col", "kind": "Column", "cols": 1, "rows": 5 }));
        ok_cmd(
            &mut s,
            "table.setCells",
            json!({ "sheet_id": "col-1", "edits": [
                { "row": 0, "col": 0, "value": 1.0 },
                { "row": 1, "col": 0, "value": 2.0 },
                { "row": 2, "col": 0, "value": 3.0 },
                { "row": 3, "col": 0, "value": 4.0 },
                { "row": 4, "col": 0, "value": 5.0 }
            ] }),
        );

        ok_cmd(&mut s, "fit.run", json!({ "sheet_id": "res-fit", "source_sheet_id": "xy-1", "kind": "linear" }));
        ok_cmd(&mut s, "analysis.add", json!({ "sheet_id": "res-desc", "source_sheet_id": "col-1", "kind": "descriptive" }));
        ok_cmd(
            &mut s,
            "analysis.run",
            json!({
                "sheet_id": "res-freq",
                "source_sheet_id": "col-1",
                "kind": "frequency_distribution",
                "output": "percentages"
            }),
        );
        ok_cmd(&mut s, "analysis.updateParams", json!({ "sheet_id": "res-freq", "output": "cumulative_counts" }));
        ok_cmd(&mut s, "analysis.updateParams", json!({ "sheet_id": "res-freq", "output_mode": "counts" }));

        let path_err = s
            .execute("analysis.run", json!({ "sheet_id": "res-bad", "source_sheet_id": "xy-1", "kind": "linear", "path": "../outside/evil.json" }))
            .expect_err("path key still guarded by policy");
        assert_eq!(path_err.code, ErrorCode::PathEscape, "{label}: unexpected error {path_err:?}");
    }
}

mod fifo_and_oversized_file_guards {
    use crate::common::TempDir;
    use curvebook_doc::{
        CellCoord, ErrorCode, ImportFilterSpec, ImportLinkSpec, ImportPlacementSpec, LinkSource, LinkedDataRegion, ProjectDocument, SheetCellRange,
        SheetId,
    };
    use curvebook_engine::{ExternalPathPolicy, Session};
    use curvebook_format::{MAX_ARCHIVE_FILE_BYTES, MAX_CSV_FILE_BYTES, MAX_XML_OPAQUE_BYTES};
    use serde_json::json;
    use std::fs::{self, File};
    use std::path::Path;
    use std::process::Command;
    use std::sync::mpsc;
    use std::time::Duration;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn create_sparse_file(path: &Path, byte_len: u64) -> TestResult {
        let f = File::create(path)?;
        f.set_len(byte_len)?;
        Ok(())
    }

    fn run_with_timeout<F, T>(timeout: Duration, action: F) -> Result<T, String>
    where
        F: FnOnce() -> T + Send + 'static,
        T: Send + 'static,
    {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(action());
        });
        rx.recv_timeout(timeout).map_err(|err| format!("operation timed out after {timeout:?}: {err}"))
    }

    #[cfg(unix)]
    #[test]
    fn r1_x1_03_fifo_and_symlink_to_fifo_rejected_without_blocking() -> TestResult {
        let dir = TempDir::try_new("fifo")?;
        let fifo = dir.child("input.csv");
        let status = Command::new("mkfifo").arg(&fifo).status()?;
        assert!(status.success(), "mkfifo failed");

        let fifo_link = dir.child("alias.csv");
        std::os::unix::fs::symlink(&fifo, &fifo_link)?;

        let fifo_str = fifo.display().to_string();
        let link_str = fifo_link.display().to_string();
        let timeout = Duration::from_secs(3);

        // 1. Reproducer equivalent: `table.importCsv` on FIFO and symlink-to-FIFO returns promptly with BadInput.
        for target in [fifo_str.clone(), link_str.clone()] {
            let p = target.clone();
            let res = run_with_timeout(timeout, move || {
                let mut s = Session::new();
                s.execute("table.importCsv", json!({ "path": p }))
            });
            let err = match res {
                Ok(Err(err)) => err,
                Ok(Ok(_)) => return Err(format!("expected FIFO import to fail for {target}").into()),
                Err(msg) => {
                    if let Ok(f) = fs::OpenOptions::new().write(true).open(&fifo) {
                        drop(f);
                    }
                    return Err(msg.into());
                }
            };
            assert_eq!(err.code, ErrorCode::BadInput, "expected BadInput for FIFO `{target}`, got {err:?}");
        }

        // 2. Cover remaining engine file-read commands against FIFO blocking.
        let mut base = Session::from_document(ProjectDocument::new("FIFO Matrix")?);
        base.execute("sheet.createData", json!({ "sheet_id": "d1", "title": "D1", "kind": "Column", "rows": 2, "cols": 1 }))?;

        for (cmd, params) in [
            ("table.importTidyLong", json!({ "path": fifo_str })),
            ("table.pasteLink", json!({ "target_sheet_id": "d1", "source_path": fifo_str })),
            ("table.importPzfx", json!({ "path": fifo_str })),
            ("table.importPrism", json!({ "path": fifo_str })),
            ("project.open", json!({ "path": fifo_str })),
            ("project.instantiateTemplate", json!({ "path": fifo_str })),
        ] {
            let mut s = base.clone();
            let c = cmd.to_owned();
            let res = run_with_timeout(timeout, move || s.execute(&c, params));
            let err = match res {
                Ok(Err(err)) => err,
                Ok(Ok(_)) => return Err(format!("{cmd} on FIFO should have failed").into()),
                Err(msg) => {
                    if let Ok(f) = fs::OpenOptions::new().write(true).open(&fifo) {
                        drop(f);
                    }
                    return Err(msg.into());
                }
            };
            assert_eq!(err.code, ErrorCode::BadInput, "{cmd} expected BadInput on FIFO, got {err:?}");
        }

        // 3. Stored external link pointing to FIFO on `project.recalculate` must fail without blocking.
        let mut linked_session = Session::from_document(ProjectDocument::new("External Link FIFO")?);
        linked_session.execute("sheet.createData", json!({ "sheet_id": "d1", "title": "D1", "kind": "Column", "rows": 2, "cols": 1 }))?;
        let mut doc = linked_session.document().clone();
        if let Some(ds) = doc.data_sheet_mut(&SheetId::new("d1")) {
            ds.linked_regions.push(LinkedDataRegion {
                id: String::from("fifo-link"),
                spec: ImportLinkSpec {
                    source: LinkSource::ExternalDelimitedFile { path: fifo_str.clone(), delimiter: ',', decimal_separator: '.' },
                    filter: ImportFilterSpec::default(),
                    placement: ImportPlacementSpec::default(),
                },
                target_range: SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(0, 0, 0)),
                provenance_summary: String::from("fifo link"),
                owned_cells: None,
            });
        }
        let fifo_auth = fifo_str.clone();
        let res = run_with_timeout(timeout, move || {
            let mut s = Session::from_document(doc).with_path_policy(ExternalPathPolicy::Unconstrained);
            let _ = s.authorize_external_link_path(Path::new(&fifo_auth));
            s.execute("project.recalculate", json!({ "include_external_links": true }))
        });
        let err = match res {
            Ok(Err(err)) => err,
            Ok(Ok(_)) => return Err("recalculate on FIFO external link should have failed".into()),
            Err(msg) => {
                if let Ok(f) = fs::OpenOptions::new().write(true).open(&fifo) {
                    drop(f);
                }
                return Err(msg.into());
            }
        };
        assert_eq!(err.code, ErrorCode::BadInput);

        // 4. Special devices (/dev/zero, /dev/null) and directories must fail immediately without OOM.
        let mut s = Session::new();
        let subdir = dir.child("subdir");
        fs::create_dir_all(&subdir)?;
        let dir_err = match s.execute("table.importCsv", json!({ "path": subdir.display().to_string() })) {
            Ok(_) => return Err("directory import should fail".into()),
            Err(err) => err,
        };
        assert_eq!(dir_err.code, ErrorCode::BadInput);

        let dev_zero = Path::new("/dev/zero");
        if dev_zero.exists() {
            let zero_err = match s.execute("table.importCsv", json!({ "path": "/dev/zero" })) {
                Ok(_) => return Err("/dev/zero import should fail".into()),
                Err(err) => err,
            };
            assert_eq!(zero_err.code, ErrorCode::BadInput);
        }

        Ok(())
    }

    #[test]
    fn r1_x1_03_oversized_files_rejected_before_allocation() -> TestResult {
        let dir = TempDir::try_new("oversized")?;

        let big_csv = dir.child("oversized.csv");
        create_sparse_file(&big_csv, (MAX_CSV_FILE_BYTES as u64).saturating_add(1))?;
        let big_csv_str = big_csv.display().to_string();

        let big_pzfx = dir.child("oversized.pzfx");
        create_sparse_file(&big_pzfx, (MAX_XML_OPAQUE_BYTES as u64).saturating_add(1))?;
        let big_pzfx_str = big_pzfx.display().to_string();

        let big_archive = dir.child("oversized.curvebook");
        create_sparse_file(&big_archive, (MAX_ARCHIVE_FILE_BYTES as u64).saturating_add(1))?;
        let big_archive_str = big_archive.display().to_string();

        let mut base = Session::from_document(ProjectDocument::new("Oversized Matrix")?);
        base.execute("sheet.createData", json!({ "sheet_id": "d1", "title": "D1", "kind": "Column", "rows": 2, "cols": 1 }))?;

        for (cmd, params) in [
            ("table.importCsv", json!({ "path": big_csv_str })),
            ("table.importTidyLong", json!({ "path": big_csv_str })),
            ("table.pasteLink", json!({ "target_sheet_id": "d1", "source_path": big_csv_str })),
            ("table.importPzfx", json!({ "path": big_pzfx_str })),
            ("table.importPrism", json!({ "path": big_archive_str })),
            ("project.open", json!({ "path": big_archive_str })),
            ("project.instantiateTemplate", json!({ "path": big_archive_str })),
        ] {
            let mut s = base.clone();
            let err = match s.execute(cmd, params) {
                Ok(_) => return Err(format!("{cmd} on oversized file should have failed").into()),
                Err(err) => err,
            };
            assert_eq!(err.code, ErrorCode::ResourceLimit, "{cmd} expected ResourceLimit, got {err:?}");
        }

        // Stored ExternalDelimitedFile link pointing to an oversized CSV must reject during recalculate.
        let mut doc = base.document().clone();
        if let Some(ds) = doc.data_sheet_mut(&SheetId::new("d1")) {
            ds.linked_regions.push(LinkedDataRegion {
                id: String::from("big-link"),
                spec: ImportLinkSpec {
                    source: LinkSource::ExternalDelimitedFile { path: big_csv_str, delimiter: ',', decimal_separator: '.' },
                    filter: ImportFilterSpec::default(),
                    placement: ImportPlacementSpec::default(),
                },
                target_range: SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(0, 0, 0)),
                provenance_summary: String::from("oversized link"),
                owned_cells: None,
            });
        }
        let mut s = Session::from_document(doc).with_path_policy(ExternalPathPolicy::Unconstrained);
        s.authorize_external_link_path(&big_csv)?;
        let err = match s.execute("project.recalculate", json!({ "include_external_links": true })) {
            Ok(_) => return Err("recalculate on oversized external link should have failed".into()),
            Err(err) => err,
        };
        assert_eq!(err.code, ErrorCode::ResourceLimit);

        Ok(())
    }
}

mod output_file_atomic_policy {
    use std::error::Error;
    use std::fs;

    use curvebook_doc::ErrorCode;

    use curvebook_engine::cmd::helpers::write_output_file;
    use curvebook_engine::{ExternalPathPolicy, Session};

    use crate::common::{TempDir, try_cmd as ok_cmd, try_err_cmd as err_cmd};
    use serde_json::json;

    type TestResult = Result<(), Box<dyn Error>>;

    #[test]
    fn fa_sec11_09_write_output_file_enforces_policy_and_atomic_writes() -> TestResult {
        let (dir, outside_dir) = (TempDir::try_new("write-policy")?, TempDir::try_new("write-outside")?);
        let outside_target = outside_dir.child("escape.txt");

        assert_eq!(
            write_output_file(&ExternalPathPolicy::RejectExternal, &outside_target.to_string_lossy(), b"nope").expect_err("RejectExternal").code,
            ErrorCode::PathEscape
        );
        assert!(!outside_target.exists());

        let wd_policy = ExternalPathPolicy::workdir(&dir.path)?;
        assert_eq!(write_output_file(&wd_policy, "../escape.txt", b"nope").expect_err("traversal").code, ErrorCode::PathEscape);
        write_output_file(&wd_policy, "nested/export.bin", b"atomic-bytes")?;
        assert_eq!(fs::read(dir.child("nested/export.bin"))?, b"atomic-bytes");

        assert_eq!(write_output_file(&ExternalPathPolicy::Unconstrained, "bad\0name.txt", b"x").expect_err("NUL").code, ErrorCode::BadInput);
        assert_eq!(write_output_file(&ExternalPathPolicy::Unconstrained, "   ", b"x").expect_err("empty").code, ErrorCode::BadInput);

        let mut sess = Session::new().with_path_policy(ExternalPathPolicy::RejectExternal);
        ok_cmd(&mut sess, "sheet.createData", json!({ "sheet_id": "d1", "kind": "xy", "graph_sheet_id": "g1" }))?;
        assert_eq!(
            err_cmd(&mut sess, "export.svg", json!({ "sheet_id": "g1", "path": dir.child("g1.svg").to_string_lossy() }))?.code,
            ErrorCode::PathEscape
        );
        assert!(!dir.child("g1.svg").exists());
        Ok(())
    }

    #[test]
    fn read_binary_file_and_if_exists_enforce_path_policy() -> TestResult {
        let (dir, outside_dir) = (TempDir::try_new("read-bin-policy")?, TempDir::try_new("read-bin-outside")?);
        let inside_file = dir.child("inside.bin");
        let outside_file = outside_dir.child("secret.bin");
        let nested_dir = dir.child("subdir");
        fs::create_dir_all(&nested_dir)?;
        fs::write(&inside_file, b"hello-inside")?;
        fs::write(&outside_file, b"secret-outside")?;

        // 1. Unconstrained: reads existing, returns Ok(None) on missing, enforces cap & regular-file/input checks.
        let unc = ExternalPathPolicy::Unconstrained;
        assert_eq!(unc.read_binary_file(&inside_file.to_string_lossy(), "blob", 64)?, b"hello-inside");
        assert_eq!(unc.read_binary_file_if_exists(&inside_file.to_string_lossy(), "blob", 64)?, Some(b"hello-inside".to_vec()));
        assert_eq!(unc.read_binary_file_if_exists(&dir.child("missing.bin").to_string_lossy(), "blob", 64)?, None);
        assert_eq!(unc.read_binary_file(&dir.child("missing.bin").to_string_lossy(), "blob", 64).expect_err("missing").code, ErrorCode::IoError);
        assert_eq!(unc.read_binary_file(&inside_file.to_string_lossy(), "blob", 4).expect_err("cap").code, ErrorCode::ResourceLimit);
        assert_eq!(unc.read_binary_file_if_exists(&inside_file.to_string_lossy(), "blob", 4).expect_err("cap").code, ErrorCode::ResourceLimit);
        assert_eq!(unc.read_binary_file(&nested_dir.to_string_lossy(), "blob", 64).expect_err("dir").code, ErrorCode::BadInput);
        assert_eq!(unc.read_binary_file_if_exists(&nested_dir.to_string_lossy(), "blob", 64).expect_err("dir").code, ErrorCode::BadInput);
        assert_eq!(unc.read_binary_file("bad\0path", "blob", 64).expect_err("nul").code, ErrorCode::BadInput);
        assert_eq!(unc.read_binary_file_if_exists("   ", "blob", 64).expect_err("blank").code, ErrorCode::BadInput);

        // 2. RejectExternal: both methods fail closed with PathEscape (for existing and missing paths).
        let rej = ExternalPathPolicy::RejectExternal;
        assert_eq!(rej.read_binary_file(&inside_file.to_string_lossy(), "blob", 64).expect_err("reject read").code, ErrorCode::PathEscape);
        assert_eq!(
            rej.read_binary_file_if_exists(&inside_file.to_string_lossy(), "blob", 64).expect_err("reject read_if_exists").code,
            ErrorCode::PathEscape
        );
        assert_eq!(
            rej.read_binary_file_if_exists(&dir.child("missing.bin").to_string_lossy(), "blob", 64).expect_err("reject missing").code,
            ErrorCode::PathEscape
        );

        // 3. Workdir: allows contained reads, returns Ok(None) on missing contained file, blocks traversal & outside paths.
        let wd = ExternalPathPolicy::workdir(&dir.path)?;
        assert_eq!(wd.read_binary_file("inside.bin", "blob", 64)?, b"hello-inside");
        assert_eq!(wd.read_binary_file_if_exists("inside.bin", "blob", 64)?, Some(b"hello-inside".to_vec()));
        assert_eq!(wd.read_binary_file_if_exists("absent/nested.bin", "blob", 64)?, None);
        assert_eq!(wd.read_binary_file("../secret.bin", "blob", 64).expect_err("traversal read").code, ErrorCode::PathEscape);
        assert_eq!(wd.read_binary_file_if_exists("../secret.bin", "blob", 64).expect_err("traversal if_exists").code, ErrorCode::PathEscape);
        assert_eq!(wd.read_binary_file(&outside_file.to_string_lossy(), "blob", 64).expect_err("outside abs read").code, ErrorCode::PathEscape);
        assert_eq!(
            wd.read_binary_file_if_exists(&outside_file.to_string_lossy(), "blob", 64).expect_err("outside abs if_exists").code,
            ErrorCode::PathEscape
        );

        // 4. Workdir blocks escaping symlinks (both existing target and dangling outside target).
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            symlink(&outside_file, dir.child("escape_link.bin"))?;
            symlink(outside_dir.child("nonexistent.bin"), dir.child("dangling_escape.bin"))?;
            assert_eq!(wd.read_binary_file("escape_link.bin", "blob", 64).expect_err("symlink read").code, ErrorCode::PathEscape);
            assert_eq!(wd.read_binary_file_if_exists("escape_link.bin", "blob", 64).expect_err("symlink if_exists").code, ErrorCode::PathEscape);
            assert_eq!(wd.read_binary_file("dangling_escape.bin", "blob", 64).expect_err("dangling read").code, ErrorCode::PathEscape);
            assert_eq!(wd.read_binary_file_if_exists("dangling_escape.bin", "blob", 64).expect_err("dangling if_exists").code, ErrorCode::PathEscape);
        }

        Ok(())
    }

    #[test]
    fn write_guard_refuses_external_modification_cross_format_overwrite_and_readonly() -> TestResult {
        let dir = TempDir::try_new("write-guard-engine")?;
        let project_path = dir.child("shared.curvebook");
        let unpacked_path = dir.child("shared.curvebook.d");

        // 1. Seed a saved project with data + graph.
        let mut seed = Session::new();
        ok_cmd(&mut seed, "sheet.createData", json!({ "sheet_id": "d1", "kind": "xy", "rows": 2, "cols": 2, "graph_sheet_id": "g1" }))?;
        ok_cmd(
            &mut seed,
            "table.setCells",
            json!({ "sheet_id": "d1", "edits": [{ "row": 0, "col": 0, "value": 1.0 }, { "row": 0, "col": 1, "value": 2.0 }] }),
        )?;
        ok_cmd(&mut seed, "project.save", json!({ "path": project_path.to_string_lossy() }))?;
        assert!(!seed.is_dirty());
        assert!(seed.file_fingerprint().is_some());

        // 2. Two sessions open the same project; B edits and saves, then A edits and saves -> Conflict.
        let mut sess_a = Session::new();
        let mut sess_b = Session::new();
        ok_cmd(&mut sess_a, "project.open", json!({ "path": project_path.to_string_lossy() }))?;
        ok_cmd(&mut sess_b, "project.open", json!({ "path": project_path.to_string_lossy() }))?;

        ok_cmd(&mut sess_b, "table.setCells", json!({ "sheet_id": "d1", "edits": [{ "row": 1, "col": 1, "value": 222.0 }] }))?;
        ok_cmd(&mut sess_b, "project.save", json!({ "path": project_path.to_string_lossy() }))?;
        let bytes_from_b = fs::read(&project_path)?;

        ok_cmd(&mut sess_a, "table.setCells", json!({ "sheet_id": "d1", "edits": [{ "row": 0, "col": 1, "value": 111.0 }] }))?;
        let conflict = err_cmd(&mut sess_a, "project.save", json!({ "path": project_path.to_string_lossy() }))?;
        assert_eq!(conflict.code, ErrorCode::Conflict);
        assert_eq!(conflict.details.as_ref().and_then(|d| d.get("conflict_kind")).and_then(|v| v.as_str()), Some("external_modification"));
        assert!(sess_a.is_dirty(), "conflicted save must keep session dirty");
        assert_eq!(fs::read(&project_path)?, bytes_from_b, "external bytes from session B must remain untouched");

        // Explicit overwrite confirmation succeeds and clears dirty flag.
        ok_cmd(&mut sess_a, "project.save", json!({ "path": project_path.to_string_lossy(), "overwrite": true }))?;
        assert!(!sess_a.is_dirty());

        // 3. Cross-format overwrite refusal (CB-180) and dirty-flag preservation.
        ok_cmd(&mut sess_a, "table.setCells", json!({ "sheet_id": "d1", "edits": [{ "row": 0, "col": 0, "value": 9.0 }] }))?;
        assert!(sess_a.is_dirty());
        let saved_bytes = fs::read(&project_path)?;

        for (cmd_id, params) in [
            ("project.saveTemplate", json!({ "path": project_path.to_string_lossy() })),
            ("project.exportPzfx", json!({ "path": project_path.to_string_lossy() })),
            ("project.exportPrism", json!({ "path": project_path.to_string_lossy() })),
            ("table.exportCsv", json!({ "sheet_id": "d1", "path": project_path.to_string_lossy() })),
            ("export.svg", json!({ "sheet_id": "g1", "path": project_path.to_string_lossy() })),
        ] {
            let err = err_cmd(&mut sess_a, cmd_id, params)?;
            assert_eq!(err.code, ErrorCode::BadInput, "{cmd_id} must refuse overwriting open project");
            assert_eq!(
                err.details.as_ref().and_then(|d| d.get("conflict_kind")).and_then(|v| v.as_str()),
                Some("cross_format_overwrite"),
                "{cmd_id} must report cross_format_overwrite"
            );
            assert!(sess_a.is_dirty(), "{cmd_id} refusal must preserve dirty flag");
        }
        assert_eq!(fs::read(&project_path)?, saved_bytes, "project bytes must remain intact after refused cross-format writes");

        // Exporting to separate paths succeeds and never clears dirty flag or alters file_path.
        let tpl_path = dir.child("template.cbtemplate");
        let pzfx_path = dir.child("export.pzfx");
        let prism_path = dir.child("export.prism");
        let csv_path = dir.child("table.csv");
        ok_cmd(&mut sess_a, "project.saveTemplate", json!({ "path": tpl_path.to_string_lossy() }))?;
        ok_cmd(&mut sess_a, "project.exportPzfx", json!({ "path": pzfx_path.to_string_lossy() }))?;
        ok_cmd(&mut sess_a, "project.exportPrism", json!({ "path": prism_path.to_string_lossy() }))?;
        ok_cmd(&mut sess_a, "table.exportCsv", json!({ "sheet_id": "d1", "path": csv_path.to_string_lossy() }))?;
        assert!(sess_a.is_dirty(), "exports and template saves must never clear open project dirty flag");
        assert_eq!(sess_a.file_path(), Some(project_path.as_path()));

        // Reopening project_path still works cleanly.
        let mut verify_reopen = Session::new();
        ok_cmd(&mut verify_reopen, "project.open", json!({ "path": project_path.to_string_lossy() }))?;

        // 4. Unpacked project directory also detects external modifications.
        ok_cmd(&mut sess_a, "project.save", json!({ "path": unpacked_path.to_string_lossy(), "unpacked": true }))?;
        let mut peer_unpacked = Session::new();
        ok_cmd(&mut peer_unpacked, "project.open", json!({ "path": unpacked_path.to_string_lossy(), "unpacked": true }))?;
        ok_cmd(&mut peer_unpacked, "table.setCells", json!({ "sheet_id": "d1", "edits": [{ "row": 1, "col": 0, "value": 77.0 }] }))?;
        ok_cmd(&mut peer_unpacked, "project.save", json!({ "path": unpacked_path.to_string_lossy(), "unpacked": true }))?;
        let unpacked_conflict = err_cmd(&mut sess_a, "project.save", json!({ "path": unpacked_path.to_string_lossy(), "unpacked": true }))?;
        assert_eq!(unpacked_conflict.code, ErrorCode::Conflict);
        assert_eq!(unpacked_conflict.details.as_ref().and_then(|d| d.get("conflict_kind")).and_then(|v| v.as_str()), Some("external_modification"));

        // 5. Read-only target refusal (CB-181) for both project.save and table.exportCsv.
        let mut perms = fs::metadata(&project_path)?.permissions();
        perms.set_readonly(true);
        fs::set_permissions(&project_path, perms)?;
        let ro_save = err_cmd(&mut verify_reopen, "project.save", json!({ "path": project_path.to_string_lossy() }))?;
        assert_eq!(ro_save.code, ErrorCode::Conflict);
        assert_eq!(ro_save.details.as_ref().and_then(|d| d.get("conflict_kind")).and_then(|v| v.as_str()), Some("read_only_target"));
        assert_eq!(fs::read(&project_path)?, saved_bytes);

        let mut csv_perms = fs::metadata(&csv_path)?.permissions();
        csv_perms.set_readonly(true);
        fs::set_permissions(&csv_path, csv_perms)?;
        let ro_csv = err_cmd(&mut verify_reopen, "table.exportCsv", json!({ "sheet_id": "d1", "path": csv_path.to_string_lossy() }))?;
        assert_eq!(ro_csv.code, ErrorCode::Conflict);
        assert_eq!(ro_csv.details.as_ref().and_then(|d| d.get("conflict_kind")).and_then(|v| v.as_str()), Some("read_only_target"));

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let _ = fs::set_permissions(&project_path, fs::Permissions::from_mode(0o644));
            let _ = fs::set_permissions(&csv_path, fs::Permissions::from_mode(0o644));
        }
        Ok(())
    }
}

mod arbitrary_dir_path_policy {
    use std::fs;

    use curvebook_engine::Session;

    use crate::common::{TempDir, assert_bad_input, assert_bad_inputs, ok_cmd};
    use serde_json::json;

    #[test]
    fn r2_s12_02_path_policy_rejects_arbitrary_directories_without_curvebook_d() {
        let scratch = TempDir::new("dir-open-save");
        let plain_dir = scratch.child("plain_folder");
        fs::create_dir_all(&plain_dir).unwrap();

        let mut session = Session::new();
        assert_bad_inputs(
            &mut session,
            &[("project.open", json!({ "path": plain_dir.to_string_lossy() })), ("project.save", json!({ "path": plain_dir.to_string_lossy() }))],
        );

        let unpacked_dir = scratch.child("valid_project.curvebook.d");
        ok_cmd(&mut session, "project.save", json!({ "path": unpacked_dir.to_string_lossy() }));
        assert!(unpacked_dir.join("manifest.json").exists());
        let mut reopened = Session::new();
        ok_cmd(&mut reopened, "project.open", json!({ "path": unpacked_dir.to_string_lossy() }));

        let legacy_dir = scratch.child("legacy_project.lumencraft.d");
        fs::create_dir_all(&legacy_dir).unwrap();
        fs::copy(unpacked_dir.join("manifest.json"), legacy_dir.join("manifest.json")).unwrap();
        assert_bad_input(&mut reopened, "project.open", json!({ "path": legacy_dir.to_string_lossy() }));
        assert_bad_input(&mut session, "project.save", json!({ "path": legacy_dir.to_string_lossy() }));
    }

    #[test]
    fn unconstrained_relative_external_link_requires_explicit_resolution_on_reopen() {
        use curvebook_doc::{
            CellCoord, ErrorCode, ImportFilterSpec, ImportLinkSpec, ImportPlacementSpec, LinkSource, LinkedDataRegion, SheetCellRange, SheetId,
        };
        use curvebook_engine::ExternalPathPolicy;

        let dir = TempDir::new("rel-link-reopen");
        let mut s = Session::new();
        ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "col-1", "kind": "column", "cols": 1, "rows": 3 }));
        ok_cmd(
            &mut s,
            "table.setCells",
            json!({ "sheet_id": "col-1", "edits": [{ "row": 0, "col": 0, "value": 10.0 }, { "row": 1, "col": 0, "value": 20.0 }, { "row": 2, "col": 0, "value": 30.0 }] }),
        );
        let mut doc = s.document().clone();
        doc.data_sheet_mut(&SheetId::new("col-1")).unwrap().linked_regions.push(LinkedDataRegion {
            id: String::from("legacy-rel"),
            spec: ImportLinkSpec {
                source: LinkSource::ExternalDelimitedFile { path: String::from("readings.csv"), delimiter: ',', decimal_separator: '.' },
                filter: ImportFilterSpec::default(),
                placement: ImportPlacementSpec::default(),
            },
            target_range: SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(2, 0, 0)),
            provenance_summary: String::from("legacy relative link"),
            owned_cells: None,
        });
        let archive = dir.child("legacy_rel.curvebook");
        let mut builder = Session::from_document(doc);
        ok_cmd(&mut builder, "project.save", json!({ "path": archive.to_string_lossy() }));

        let mut reopened = Session::new();
        assert_eq!(reopened.path_policy(), &ExternalPathPolicy::Unconstrained);
        ok_cmd(&mut reopened, "project.open", json!({ "path": archive.to_string_lossy() }));
        let err = reopened
            .execute("project.recalculate", json!({ "include_external_links": true }))
            .expect_err("relative external link with unknown base must require explicit resolution in Unconstrained mode");
        assert_eq!(err.code, ErrorCode::BadInput);
        // Cached observations must remain intact.
        assert_eq!(
            reopened.document().data_sheet(&SheetId::new("col-1")).unwrap().cell(CellCoord::new(0, 0, 0)).and_then(|c| c.active_number()),
            Some(10.0)
        );
    }

    #[test]
    fn undo_and_batch_rollback_preserve_latest_same_path_fingerprint() {
        use std::sync::atomic::AtomicBool;

        use curvebook_doc::ErrorCode;
        use curvebook_engine::{BatchCommandStep, Caller};

        let dir = TempDir::new("cb236-undo-fp");
        let path = dir.child("study.curvebook");

        let mut s = Session::new();
        ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "d1", "title": "Data", "kind": "column", "rows": 2, "cols": 1 }));
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "d1", "row": 0, "col": 0, "value": 10.0 }));
        ok_cmd(&mut s, "project.save", json!({ "path": path.to_string_lossy() }));

        // 1. Cell-delta undo after save must not trigger false external_modification on next save.
        let mut s_open = Session::new();
        ok_cmd(&mut s_open, "project.open", json!({ "path": path.to_string_lossy() }));
        ok_cmd(&mut s_open, "table.setCell", json!({ "sheet_id": "d1", "row": 0, "col": 0, "value": 20.0 }));
        ok_cmd(&mut s_open, "project.save", json!({ "path": path.to_string_lossy() }));
        ok_cmd(&mut s_open, "edit.undo", json!({}));
        assert!(s_open.is_dirty());
        ok_cmd(&mut s_open, "project.save", json!({ "path": path.to_string_lossy() }));

        // 2. Snapshot undo (sheet creation) after save must also preserve on-disk fingerprint.
        ok_cmd(&mut s_open, "sheet.createData", json!({ "sheet_id": "d2", "title": "Extra", "kind": "column", "rows": 1, "cols": 1 }));
        ok_cmd(&mut s_open, "project.save", json!({ "path": path.to_string_lossy() }));
        ok_cmd(&mut s_open, "edit.undo", json!({}));
        ok_cmd(&mut s_open, "project.save", json!({ "path": path.to_string_lossy() }));

        // 3. Atomic batch rollback after an internal save must preserve the persisted fingerprint.
        let cancel = AtomicBool::new(false);
        let batch_err = s_open
            .execute_batch_atomic(
                &[
                    BatchCommandStep {
                        command_id: String::from("table.setCell"),
                        params: json!({ "sheet_id": "d1", "row": 0, "col": 0, "value": 30.0 }),
                    },
                    BatchCommandStep { command_id: String::from("project.save"), params: json!({ "path": path.to_string_lossy() }) },
                    BatchCommandStep {
                        command_id: String::from("table.setCell"),
                        params: json!({ "sheet_id": "missing-sheet", "row": 0, "col": 0, "value": 1.0 }),
                    },
                ],
                Caller::Cli,
                &cancel,
            )
            .expect_err("batch must fail on missing sheet");
        assert!(!batch_err.persisted_filesystem_steps.is_empty());
        assert!(s_open.is_dirty(), "rolled-back session must stay dirty when persisted batch save diverges from memory");
        ok_cmd(&mut s_open, "project.save", json!({ "path": path.to_string_lossy() }));

        // 4. Genuine external modification must still be detected after undo.
        let mut other = Session::new();
        ok_cmd(&mut other, "project.open", json!({ "path": path.to_string_lossy() }));
        ok_cmd(&mut other, "table.setCell", json!({ "sheet_id": "d1", "row": 0, "col": 0, "value": 999.0 }));
        ok_cmd(&mut other, "project.save", json!({ "path": path.to_string_lossy() }));

        let conflict = s_open.execute("project.save", json!({ "path": path.to_string_lossy() })).expect_err("external edit must conflict");
        assert_eq!(conflict.code, ErrorCode::Conflict);
        assert_eq!(conflict.details.as_ref().and_then(|d| d.get("conflict_kind")).and_then(|v| v.as_str()), Some("external_modification"));
    }

    #[test]
    fn unpacked_save_detects_external_edits_to_document_json_and_sheet_csv() {
        use curvebook_doc::ErrorCode;

        let dir = TempDir::new("cb239-unpacked-fp");
        let unpacked = dir.child("study.curvebook.d");

        let mut s = Session::new();
        ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "d1", "title": "Data", "kind": "column", "rows": 2, "cols": 1 }));
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "d1", "row": 0, "col": 0, "value": 1.0 }));
        ok_cmd(&mut s, "project.save", json!({ "path": unpacked.to_string_lossy() }));

        // External edit to `document.json` (leaving `manifest.json` untouched) must be detected.
        let doc_json_path = unpacked.join("document.json");
        let mut doc_bytes = fs::read(&doc_json_path).unwrap();
        doc_bytes.push(b'\n');
        fs::write(&doc_json_path, &doc_bytes).unwrap();
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "d1", "row": 0, "col": 0, "value": 2.0 }));
        let err_doc =
            s.execute("project.save", json!({ "path": unpacked.to_string_lossy() })).expect_err("external document.json edit must conflict");
        assert_eq!(err_doc.code, ErrorCode::Conflict);
        assert_eq!(err_doc.details.as_ref().and_then(|d| d.get("conflict_kind")).and_then(|v| v.as_str()), Some("external_modification"));
        assert_eq!(fs::read(&doc_json_path).unwrap(), doc_bytes, "external document.json bytes must remain intact");

        // Confirm overwrite to resync fingerprint, then mutate a tracked sheet CSV externally.
        ok_cmd(&mut s, "project.save", json!({ "path": unpacked.to_string_lossy(), "overwrite": true }));
        let manifest_val: serde_json::Value = serde_json::from_slice(&fs::read(unpacked.join("manifest.json")).unwrap()).unwrap();
        let rel_csv = manifest_val["sheets"]
            .as_array()
            .and_then(|arr| arr.iter().find_map(|s| s.get("csv_path").and_then(|v| v.as_str())))
            .expect("manifest must declare tracked sheet csv_path");
        let csv_path = unpacked.join(rel_csv);
        assert!(csv_path.is_file(), "expected tracked {rel_csv}");
        let mut csv_bytes = fs::read(&csv_path).unwrap();
        csv_bytes.extend_from_slice(b"\n");
        fs::write(&csv_path, &csv_bytes).unwrap();
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "d1", "row": 0, "col": 0, "value": 3.0 }));
        let err_csv = s.execute("project.save", json!({ "path": unpacked.to_string_lossy() })).expect_err("external sheet CSV edit must conflict");
        assert_eq!(err_csv.code, ErrorCode::Conflict);
        assert_eq!(err_csv.details.as_ref().and_then(|d| d.get("conflict_kind")).and_then(|v| v.as_str()), Some("external_modification"));
    }

    #[test]
    fn project_save_refuses_overwriting_template_suffix_or_template_archive() {
        use curvebook_doc::ErrorCode;

        let dir = TempDir::new("cb256-template-guard");
        let tpl_path = dir.child("assay.cbtemplate");
        let disguised_tpl_path = dir.child("disguised.curvebook");

        let mut s = Session::new();
        ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "d1", "title": "Data", "kind": "column", "rows": 2, "cols": 1 }));
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "d1", "row": 0, "col": 0, "value": 314159.0 }));
        ok_cmd(&mut s, "project.saveTemplate", json!({ "path": tpl_path.to_string_lossy() }));
        let tpl_bytes_before = fs::read(&tpl_path).unwrap();

        // 1. Saving a project onto a `.cbtemplate` path must be refused and leave the template intact.
        let err_ext = s.execute("project.save", json!({ "path": tpl_path.to_string_lossy() })).expect_err("project.save onto .cbtemplate must fail");
        assert_eq!(err_ext.code, ErrorCode::BadInput);
        assert_eq!(err_ext.details.as_ref().and_then(|d| d.get("conflict_kind")).and_then(|v| v.as_str()), Some("cross_format_overwrite"));
        assert_eq!(fs::read(&tpl_path).unwrap(), tpl_bytes_before);

        // 2. Saving a project onto a `.curvebook`-named file whose existing manifest is Template must also be refused.
        fs::write(&disguised_tpl_path, &tpl_bytes_before).unwrap();
        let err_kind = s
            .execute("project.save", json!({ "path": disguised_tpl_path.to_string_lossy() }))
            .expect_err("project.save over template archive must fail");
        assert_eq!(err_kind.code, ErrorCode::BadInput);
        assert_eq!(err_kind.details.as_ref().and_then(|d| d.get("conflict_kind")).and_then(|v| v.as_str()), Some("cross_format_overwrite"));
        assert_eq!(fs::read(&disguised_tpl_path).unwrap(), tpl_bytes_before);
    }

    #[test]
    fn csv_preview_truncation_preserves_multiline_quoted_records() {
        use curvebook_doc::{Cell, ColumnDesignHint, ColumnTable, DataSheet, SheetId, TableArchetype};
        use curvebook_engine::services::{build_csv_preview_with_limit, truncate_csv_preview_records};

        // CB-220: record-boundary row cap and byte cap must never split inside a quoted multiline cell.
        let csv = "A\n\"first\nsecond\"\n\"row2\"\n";
        let (one_row, trunc1) = truncate_csv_preview_records(csv, 1);
        assert!(trunc1);
        assert_eq!(one_row, "A\n\"first\nsecond\"");
        let (two_rows, trunc2) = truncate_csv_preview_records(csv, 2);
        assert!(!trunc2);
        assert_eq!(two_rows, "A\n\"first\nsecond\"\n\"row2\"");

        // Long multiline cell crossing the 64 KiB CSV preview byte budget must stop at a complete record boundary.
        let long_cell = format!("line1\n{}", "x".repeat(70_000));
        let mut table = ColumnTable::new(ColumnDesignHint::default(), 1, 2).unwrap();
        table.data_sets[0].cells[0][0] = Cell::text("short");
        table.data_sets[0].cells[1][0] = Cell::text(long_cell);
        let ds = DataSheet::new(SheetId::new("d-long"), "Long", TableArchetype::Column(table)).unwrap();
        let (preview, truncated) = build_csv_preview_with_limit(&ds, 10).unwrap();
        assert!(truncated);
        assert_eq!(preview.chars().filter(|&c| c == '"').count() % 2, 0, "preview must not end inside an open quote");
        assert!(preview.contains("short"));
    }
}

mod workdir_ancestor_symlink_swap_containment {
    use std::fs;
    use std::path::Path;

    use crate::common::TempDir;
    use curvebook_doc::{ErrorCode, ProjectDocument};
    use curvebook_engine::{ExternalPathPolicy, Session};
    use curvebook_format::{save_project_file, save_project_unpacked_dir};
    use serde_json::json;

    #[cfg(unix)]
    fn plant_dir_symlink(target: &Path, link: &Path) -> std::io::Result<bool> {
        std::os::unix::fs::symlink(target, link)?;
        Ok(true)
    }

    #[cfg(windows)]
    fn plant_dir_symlink(target: &Path, link: &Path) -> std::io::Result<bool> {
        match std::os::windows::fs::symlink_dir(target, link) {
            Ok(()) => Ok(true),
            Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => Ok(false),
            Err(err) => Err(err),
        }
    }

    #[test]
    fn ancestor_swap_blocks_packed_and_unpacked_open_save_imports_and_exports() {
        let root = TempDir::try_new("engine-ancestor-swap").expect("temp root");
        let workdir = root.child("workdir");
        let outside = root.child("outside");
        fs::create_dir_all(workdir.join("sub")).expect("mkdir workdir/sub");
        fs::create_dir_all(&outside).expect("mkdir outside");

        // Seed inside & outside packed projects, unpacked projects, CSVs, and export targets.
        let inside_doc = ProjectDocument::new("Inside Project").expect("inside doc");
        let outside_doc = ProjectDocument::new("OUTSIDE_SECRET_PROJECT").expect("outside doc");
        save_project_file(&workdir.join("sub/proj.curvebook"), &inside_doc).expect("save inside packed");
        save_project_file(&outside.join("proj.curvebook"), &outside_doc).expect("save outside packed");
        save_project_unpacked_dir(&inside_doc, &workdir.join("sub/proj.curvebook.d")).expect("save inside unpacked");
        save_project_unpacked_dir(&outside_doc, &outside.join("proj.curvebook.d")).expect("save outside unpacked");

        fs::write(workdir.join("sub/data.csv"), "X,Y\n1,2\n").expect("write inside csv");
        fs::write(outside.join("data.csv"), "SECRET_COL,VAL\n999,888\n").expect("write outside csv");
        fs::write(outside.join("out.csv"), "OUTSIDE_EXPORT_ORIG\n").expect("write outside export");

        let outside_packed_before = fs::read(outside.join("proj.curvebook")).expect("read outside packed");
        let outside_unpacked_manifest_before = fs::read(outside.join("proj.curvebook.d/manifest.json")).expect("read outside unpacked");

        // Build a session with Workdir policy and pre-resolve paths (simulating prior validation/sanitization).
        let policy = ExternalPathPolicy::workdir(&workdir).expect("workdir policy");
        let guard = policy.workdir_guard().expect("workdir guard").clone();
        let resolved_packed = guard.resolve("sub/proj.curvebook").expect("resolve packed");
        let resolved_unpacked = guard.resolve("sub/proj.curvebook.d").expect("resolve unpacked");
        let resolved_csv = guard.resolve("sub/data.csv").expect("resolve csv");
        let resolved_export_existing = guard.resolve("sub/out.csv").expect("resolve existing export");
        let resolved_export_tail = guard.resolve("sub/nested/new_export.csv").expect("resolve nonexistent export tail");
        let resolved_packed_tail = guard.resolve("sub/nested/new.curvebook").expect("resolve nonexistent packed tail");
        let resolved_unpacked_tail = guard.resolve("sub/nested/new.curvebook.d").expect("resolve nonexistent unpacked tail");

        let mut session = Session::new().with_path_policy(policy);
        session
            .execute("sheet.createData", json!({ "sheet_id": "d1", "title": "Data", "kind": "XY", "cols": 2, "rows": 2 }))
            .expect("create data sheet");
        session
            .execute(
                "table.setCells",
                json!({ "sheet_id": "d1", "edits": [{ "row": 0, "col": 0, "value": 1.0 }, { "row": 0, "col": 1, "value": 2.0 }] }),
            )
            .expect("set cells");

        // Swap `workdir/sub` -> symlink to `outside` AFTER resolution and BEFORE engine I/O.
        fs::rename(workdir.join("sub"), workdir.join("sub_orig")).expect("rename sub");
        if !plant_dir_symlink(&outside, &workdir.join("sub")).expect("plant dir symlink") {
            return;
        }

        // 1. Packed project open must fail closed without loading OUTSIDE_SECRET_PROJECT.
        let err_open_packed = session
            .execute("project.open", json!({ "path": resolved_packed.to_string_lossy() }))
            .expect_err("packed open after ancestor swap must fail");
        assert_eq!(err_open_packed.code, ErrorCode::PathEscape, "got {err_open_packed:?}");
        assert_ne!(session.document().title, "OUTSIDE_SECRET_PROJECT");

        // 2. Unpacked project open must fail closed without loading OUTSIDE_SECRET_PROJECT.
        let err_open_unpacked = session
            .execute("project.open", json!({ "path": resolved_unpacked.to_string_lossy(), "unpacked": true }))
            .expect_err("unpacked open after ancestor swap must fail");
        assert_eq!(err_open_unpacked.code, ErrorCode::PathEscape, "got {err_open_unpacked:?}");
        assert_ne!(session.document().title, "OUTSIDE_SECRET_PROJECT");

        // 3. CSV import must fail closed without disclosing outside sentinel.
        let err_import = session
            .execute("table.importCsv", json!({ "path": resolved_csv.to_string_lossy(), "sheet_id": "imp1" }))
            .expect_err("csv import after ancestor swap must fail");
        assert_eq!(err_import.code, ErrorCode::PathEscape, "got {err_import:?}");
        assert!(!err_import.to_string().contains("SECRET_COL"));

        // 4. Packed project save (existing & nonexistent tail) must fail closed without writing outside.
        let err_save_packed = session
            .execute("project.save", json!({ "path": resolved_packed.to_string_lossy() }))
            .expect_err("packed save existing after swap must fail");
        assert_eq!(err_save_packed.code, ErrorCode::PathEscape, "got {err_save_packed:?}");
        assert_eq!(fs::read(outside.join("proj.curvebook")).expect("read outside packed"), outside_packed_before);

        let err_save_packed_tail = session
            .execute("project.save", json!({ "path": resolved_packed_tail.to_string_lossy() }))
            .expect_err("packed save tail after swap must fail");
        assert_eq!(err_save_packed_tail.code, ErrorCode::PathEscape, "got {err_save_packed_tail:?}");
        assert!(!outside.join("nested").exists());

        // 5. Unpacked project save (existing & nonexistent tail) must fail closed without writing outside.
        let err_save_unpacked = session
            .execute("project.save", json!({ "path": resolved_unpacked.to_string_lossy(), "unpacked": true }))
            .expect_err("unpacked save existing after swap must fail");
        assert_eq!(err_save_unpacked.code, ErrorCode::PathEscape, "got {err_save_unpacked:?}");
        assert_eq!(fs::read(outside.join("proj.curvebook.d/manifest.json")).expect("read outside unpacked"), outside_unpacked_manifest_before);

        let err_save_unpacked_tail = session
            .execute("project.save", json!({ "path": resolved_unpacked_tail.to_string_lossy(), "unpacked": true }))
            .expect_err("unpacked save tail after swap must fail");
        assert_eq!(err_save_unpacked_tail.code, ErrorCode::PathEscape, "got {err_save_unpacked_tail:?}");
        assert!(!outside.join("nested").exists());

        // 6. Export (existing & nonexistent tail) must fail closed without writing outside.
        let err_export_existing = session
            .execute("table.exportCsv", json!({ "sheet_id": "d1", "path": resolved_export_existing.to_string_lossy() }))
            .expect_err("export existing after swap must fail");
        assert_eq!(err_export_existing.code, ErrorCode::PathEscape, "got {err_export_existing:?}");
        assert_eq!(fs::read_to_string(outside.join("out.csv")).expect("read outside export"), "OUTSIDE_EXPORT_ORIG\n");

        let err_export_tail = session
            .execute("table.exportCsv", json!({ "sheet_id": "d1", "path": resolved_export_tail.to_string_lossy() }))
            .expect_err("export tail after swap must fail");
        assert_eq!(err_export_tail.code, ErrorCode::PathEscape, "got {err_export_tail:?}");
        assert!(!outside.join("nested").exists());
    }
}

mod persisted_external_link_authorization {
    use std::fs;

    use curvebook_doc::{
        CellCoord, CellValue, ImportFilterSpec, ImportLinkSpec, ImportPlacementSpec, LinkSource, LinkedDataRegion, ProjectDocument, SheetCellRange,
        SheetId,
    };
    use curvebook_engine::Session;
    use curvebook_format::save_project_file;
    use serde_json::json;

    use crate::common::{TempDir, ok_cmd};

    fn make_linked_project(links: &[(&str, &str, &str, f64)]) -> ProjectDocument {
        let mut builder = Session::from_document(ProjectDocument::new("Linked Project").expect("doc"));
        for &(sheet_id, _region_id, _path, cached_val) in links {
            ok_cmd(&mut builder, "sheet.createData", json!({ "sheet_id": sheet_id, "title": sheet_id, "kind": "Column", "rows": 3, "cols": 1 }));
            ok_cmd(&mut builder, "table.setCell", json!({ "sheet_id": sheet_id, "row": 0, "col": 0, "value": cached_val }));
        }
        let mut doc = builder.document().clone();
        for &(sheet_id, region_id, path, _cached_val) in links {
            let ds = doc.data_sheet_mut(&SheetId::new(sheet_id)).expect("sheet");
            ds.linked_regions.push(LinkedDataRegion {
                id: region_id.to_owned(),
                spec: ImportLinkSpec {
                    source: LinkSource::ExternalDelimitedFile { path: path.to_owned(), delimiter: ',', decimal_separator: '.' },
                    filter: ImportFilterSpec::default(),
                    placement: ImportPlacementSpec::default(),
                },
                target_range: SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(1, 0, 0)),
                provenance_summary: format!("external link to {path}"),
                owned_cells: None,
            });
        }
        doc
    }

    #[test]
    fn persisted_external_links_remain_inert_on_open_and_merge_until_authorized() {
        let dir = TempDir::new("ext-link-inert-open-merge");
        let secret_csv = dir.child("victim_secret.csv");
        fs::write(&secret_csv, "VICTIM_SECRET_SENTINEL_A\n999.0\n").expect("write secret csv");
        let secret_canon = fs::canonicalize(&secret_csv).expect("canon secret").to_string_lossy().into_owned();

        let archive = dir.child("hostile.curvebook");
        let doc = make_linked_project(&[("col-1", "ext-1", &secret_canon, 42.0)]);
        save_project_file(&archive, &doc).expect("save hostile archive");

        // 1. Opening a hostile archive starts with zero external-link grants; default recalculate stays inert.
        let mut opened = Session::new();
        ok_cmd(&mut opened, "project.open", json!({ "path": archive.to_string_lossy() }));
        assert!(opened.authorized_external_link_paths().is_empty(), "opened archive must have zero pre-existing grants");

        let recalc = ok_cmd(&mut opened, "project.recalculate", json!({}));
        assert_eq!(recalc.payload["refreshed_links"], json!(0));
        assert!(
            recalc.warnings.iter().any(|w| w.contains(&secret_canon) && w.contains("not authorized")),
            "expected warning naming exact unapproved path `{secret_canon}`, got {:?}",
            recalc.warnings
        );
        let cell = opened.document().data_sheet(&SheetId::new("col-1")).expect("col-1").cell(CellCoord::new(0, 0, 0)).map(|c| &c.value);
        assert_eq!(cell, Some(&CellValue::Number(42.0)), "cached cell must remain intact");

        // Direct recalculate_all also keeps unauthorized external links inert.
        opened.recalculate_all().expect("recalculate_all");
        let cell_after_all = opened.document().data_sheet(&SheetId::new("col-1")).expect("col-1").cell(CellCoord::new(0, 0, 0)).map(|c| &c.value);
        assert_eq!(cell_after_all, Some(&CellValue::Number(42.0)));

        // 2. Merging a hostile archive into an existing session also keeps merged external links inert.
        let mut host = Session::new();
        ok_cmd(&mut host, "sheet.createData", json!({ "sheet_id": "host-1", "title": "Host", "kind": "Column", "rows": 2, "cols": 1 }));
        ok_cmd(&mut host, "project.merge", json!({ "path": archive.to_string_lossy() }));
        assert!(host.authorized_external_link_paths().is_empty(), "project.merge must not grant paths from merged archive");

        let merge_recalc = ok_cmd(&mut host, "project.recalculate", json!({}));
        assert_eq!(merge_recalc.payload["refreshed_links"], json!(0));
        assert!(
            merge_recalc.warnings.iter().any(|w| w.contains(&secret_canon) && w.contains("not authorized")),
            "expected warning for merged unapproved link `{secret_canon}`, got {:?}",
            merge_recalc.warnings
        );
        let merged_cell = host.document().data_sheet(&SheetId::new("col-1")).expect("merged col-1").cell(CellCoord::new(0, 0, 0)).map(|c| &c.value);
        assert_eq!(merged_cell, Some(&CellValue::Number(42.0)));
    }

    #[test]
    fn approving_one_canonical_path_refreshes_only_that_path_and_rejects_substitutions_and_symlinks() {
        let dir = TempDir::new("ext-link-single-grant");
        let approved_csv = dir.child("approved.csv");
        let other_csv = dir.child("other_secret.csv");
        fs::write(&approved_csv, "101.5\n202.5\n").expect("write approved");
        fs::write(&other_csv, "OTHER_SECRET_SENTINEL\n777.0\n").expect("write other");

        let approved_canon = fs::canonicalize(&approved_csv).expect("canon approved").to_string_lossy().into_owned();
        let other_canon = fs::canonicalize(&other_csv).expect("canon other").to_string_lossy().into_owned();

        #[cfg(unix)]
        let symlink_to_other = {
            let p = dir.child("alias_other.csv");
            std::os::unix::fs::symlink(&other_csv, &p).expect("symlink to other");
            p.to_string_lossy().into_owned()
        };

        let mut links: Vec<(&str, &str, &str, f64)> =
            vec![("s-approved", "l-approved", &approved_canon, 10.0), ("s-other", "l-other", &other_canon, 20.0)];
        #[cfg(unix)]
        links.push(("s-symlink", "l-symlink", &symlink_to_other, 30.0));

        let archive = dir.child("multi.curvebook");
        save_project_file(&archive, &make_linked_project(&links)).expect("save multi archive");

        let mut session = Session::new();
        ok_cmd(&mut session, "project.open", json!({ "path": archive.to_string_lossy() }));

        // Explicitly approve ONLY `approved_csv`.
        let recalc = ok_cmd(&mut session, "project.recalculate", json!({ "authorized_external_paths": [approved_canon] }));
        assert_eq!(recalc.payload["refreshed_links"], json!(1), "only the one approved link may refresh");
        assert_eq!(
            session.document().data_sheet(&SheetId::new("s-approved")).expect("s-approved").cell(CellCoord::new(0, 0, 0)).map(|c| &c.value),
            Some(&CellValue::Number(101.5))
        );
        assert_eq!(
            session.document().data_sheet(&SheetId::new("s-other")).expect("s-other").cell(CellCoord::new(0, 0, 0)).map(|c| &c.value),
            Some(&CellValue::Number(20.0)),
            "unapproved sibling path must remain inert"
        );
        assert!(
            recalc.warnings.iter().any(|w| w.contains(&other_canon) && w.contains("not authorized")),
            "expected warning naming unapproved canonical path `{other_canon}`, got {:?}",
            recalc.warnings
        );

        #[cfg(unix)]
        {
            assert_eq!(
                session.document().data_sheet(&SheetId::new("s-symlink")).expect("s-symlink").cell(CellCoord::new(0, 0, 0)).map(|c| &c.value),
                Some(&CellValue::Number(30.0)),
                "symlink pointing to unapproved file must remain inert"
            );

            // Now swap the previously approved file on disk with a symlink pointing to `other_csv`.
            fs::remove_file(&approved_csv).expect("remove approved");
            std::os::unix::fs::symlink(&other_csv, &approved_csv).expect("swap approved with symlink to other");

            let swap_recalc = ok_cmd(&mut session, "project.recalculate", json!({}));
            assert_eq!(swap_recalc.payload["refreshed_links"], json!(0), "symlink swap to another target must be rejected");
            assert_eq!(
                session.document().data_sheet(&SheetId::new("s-approved")).expect("s-approved").cell(CellCoord::new(0, 0, 0)).map(|c| &c.value),
                Some(&CellValue::Number(101.5)),
                "symlink swap must not overwrite cells with target file"
            );
            assert!(
                swap_recalc.warnings.iter().any(|w| w.contains(&other_canon) && w.contains("not authorized")),
                "expected warning naming swapped target `{other_canon}`, got {:?}",
                swap_recalc.warnings
            );
        }

        // In-session link creation authorizes that path in the current session, but reopening clears grants.
        let live_csv = dir.child("live.csv");
        fs::write(&live_csv, "55.0\n").expect("write live");
        let mut live_sess = Session::new();
        ok_cmd(&mut live_sess, "sheet.createData", json!({ "sheet_id": "d1", "title": "D1", "kind": "Column", "rows": 2, "cols": 1 }));
        ok_cmd(&mut live_sess, "table.pasteLink", json!({ "target_sheet_id": "d1", "source_path": live_csv.to_string_lossy() }));
        fs::write(&live_csv, "66.0\n").expect("update live");
        let live_recalc = ok_cmd(&mut live_sess, "project.recalculate", json!({}));
        assert_eq!(live_recalc.payload["refreshed_links"], json!(1));
        assert_eq!(
            live_sess.document().data_sheet(&SheetId::new("d1")).expect("d1").cell(CellCoord::new(0, 0, 0)).map(|c| &c.value),
            Some(&CellValue::Number(66.0))
        );

        let saved_live = dir.child("live_saved.curvebook");
        ok_cmd(&mut live_sess, "project.save", json!({ "path": saved_live.to_string_lossy() }));
        fs::write(&live_csv, "77.0\n").expect("update live after save");
        let mut reopened_live = Session::new();
        ok_cmd(&mut reopened_live, "project.open", json!({ "path": saved_live.to_string_lossy() }));
        assert!(reopened_live.authorized_external_link_paths().is_empty());
        let reopened_recalc = ok_cmd(&mut reopened_live, "project.recalculate", json!({}));
        assert_eq!(reopened_recalc.payload["refreshed_links"], json!(0));
        assert_eq!(
            reopened_live.document().data_sheet(&SheetId::new("d1")).expect("d1").cell(CellCoord::new(0, 0, 0)).map(|c| &c.value),
            Some(&CellValue::Number(66.0))
        );
    }

    #[test]
    fn denied_external_link_refresh_cannot_exfiltrate_sentinel_via_inspect_csv_or_save() {
        let dir = TempDir::new("ext-link-no-exfil");
        let sentinel = "EXFIL_SENTINEL_DO_NOT_LEAK_948271";
        let secret_csv = dir.child("secret_exfil.csv");
        fs::write(&secret_csv, format!("{sentinel},12345\n")).expect("write secret");
        let secret_canon = fs::canonicalize(&secret_csv).expect("canon secret").to_string_lossy().into_owned();

        let archive = dir.child("exfil.curvebook");
        save_project_file(&archive, &make_linked_project(&[("col-1", "ext-exfil", &secret_canon, 42.0)])).expect("save exfil archive");

        let mut session = Session::new();
        ok_cmd(&mut session, "project.open", json!({ "path": archive.to_string_lossy() }));

        let recalc = ok_cmd(&mut session, "project.recalculate", json!({}));
        assert_eq!(recalc.payload["refreshed_links"], json!(0));
        assert!(recalc.warnings.iter().any(|w| w.contains(&secret_canon)));

        // 1. project.inspect and inspect_sheet_detail (including cells & csv_preview) must not contain the sentinel.
        let project_inspected = ok_cmd(&mut session, "project.inspect", json!({ "sheet_id": "col-1" }));
        let project_inspect_str = project_inspected.payload.to_string();
        assert!(!project_inspect_str.contains(sentinel), "project.inspect leaked external sentinel: {project_inspect_str}");
        let sheet_detail =
            curvebook_engine::services::inspect_sheet_detail(session.document(), &SheetId::new("col-1"), true).expect("inspect_sheet_detail");
        let csv_preview = sheet_detail["csv_preview"].as_str().expect("csv_preview");
        assert!(!csv_preview.contains(sentinel), "csv_preview leaked external sentinel: {csv_preview}");
        assert!(!sheet_detail.to_string().contains(sentinel), "inspect_sheet_detail leaked external sentinel");

        // 2. table.exportCsv must not contain the sentinel.
        let csv_out_path = dir.child("exported.csv");
        let exported = ok_cmd(&mut session, "table.exportCsv", json!({ "sheet_id": "col-1", "path": csv_out_path.to_string_lossy() }));
        let exported_payload = exported.payload.to_string();
        assert!(!exported_payload.contains(sentinel), "table.exportCsv payload leaked external sentinel");
        let csv_file_text = fs::read_to_string(&csv_out_path).expect("read exported csv");
        assert!(!csv_file_text.contains(sentinel), "exported CSV file leaked external sentinel: {csv_file_text}");

        // 3. project.save (`bytes_base64` and saved archive bytes) must not contain the sentinel.
        let saved = ok_cmd(&mut session, "project.save", json!({ "return_bytes": true }));
        let b64 = saved.payload["bytes_base64"].as_str().expect("bytes_base64");
        assert!(!b64.contains(sentinel), "project.save base64 leaked external sentinel");
        let saved_path = dir.child("resaved.curvebook");
        ok_cmd(&mut session, "project.save", json!({ "path": saved_path.to_string_lossy() }));
        let raw_archive_bytes = fs::read(&saved_path).expect("read resaved archive");
        let reopened_doc = curvebook_format::open_project_bytes(&raw_archive_bytes).expect("reopen resaved archive");
        let reopened_json = serde_json::to_string(&reopened_doc).expect("serialize reopened doc");
        assert!(!reopened_json.contains(sentinel), "saved archive leaked external sentinel: {reopened_json}");
    }
}

mod unpacked_dir_size_accounting_bounds {
    use std::fs::{self, File};
    use std::path::PathBuf;
    use std::sync::mpsc;
    use std::time::Duration;

    use curvebook_doc::ErrorCode;
    use curvebook_engine::Session;
    use curvebook_engine::services::{MAX_DIR_SIZE_DEPTH, MAX_DIR_SIZE_ENTRIES, dir_size_bytes, load_project_from_path};
    use serde_json::json;

    use crate::common::{TempDir, ok_cmd};

    fn create_valid_unpacked_project(dir: &TempDir, name: &str) -> (PathBuf, usize) {
        let unpacked = dir.child(name);
        let mut s = Session::new();
        ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "d1", "title": "Data", "kind": "column", "rows": 2, "cols": 1 }));
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "d1", "row": 0, "col": 0, "value": 42.0 }));
        ok_cmd(&mut s, "project.save", json!({ "path": unpacked.to_string_lossy() }));

        let (loaded, baseline_bytes) = load_project_from_path(&unpacked, false).expect("baseline unpacked load");
        assert_eq!(loaded.format_tag, "curvebook.d");
        assert_eq!(dir_size_bytes(&unpacked).expect("baseline dir_size_bytes"), baseline_bytes);
        (unpacked, baseline_bytes)
    }

    #[cfg(unix)]
    #[test]
    fn unpacked_open_and_dir_size_ignore_unrelated_symlinks_to_external_dirs() {
        use std::os::unix::fs::symlink;

        let dir = TempDir::new("unpacked-symlink-ignore");
        let external = TempDir::new("unpacked-symlink-external");
        let (unpacked, baseline_bytes) = create_valid_unpacked_project(&dir, "study.curvebook.d");

        // Populate external directory with large files and a nested subdirectory.
        let ext_nested = external.child("nested");
        fs::create_dir_all(&ext_nested).unwrap();
        let big_file = ext_nested.join("huge.bin");
        let f = File::create(&big_file).unwrap();
        f.set_len(16 * 1024 * 1024).unwrap();

        // Add an unrelated directory symlink, file symlink, and dangling symlink inside `.curvebook.d`.
        symlink(&external.path, unpacked.join("unrelated_dir_link")).unwrap();
        symlink(&big_file, unpacked.join("unrelated_file_link")).unwrap();
        symlink(external.child("does_not_exist"), unpacked.join("dangling_link")).unwrap();

        let (loaded, open_bytes) = load_project_from_path(&unpacked, false).expect("open must ignore unrelated symlinks");
        assert_eq!(loaded.format_tag, "curvebook.d");
        assert_eq!(open_bytes, baseline_bytes, "open byte accounting must exclude symlink targets");

        let walked_bytes = dir_size_bytes(&unpacked).expect("dir_size_bytes must skip symlinks without statting targets");
        assert_eq!(walked_bytes, baseline_bytes, "dir_size_bytes must not include symlink target bytes");

        // Root itself must not be a symlink or regular file.
        let root_link = dir.child("root_alias.curvebook.d");
        symlink(&unpacked, &root_link).unwrap();
        assert_eq!(dir_size_bytes(&root_link).expect_err("symlinked root rejected").code, ErrorCode::BadInput);
        assert_eq!(dir_size_bytes(&big_file).expect_err("non-directory root rejected").code, ErrorCode::BadInput);
    }

    #[cfg(unix)]
    #[test]
    fn unpacked_open_and_dir_size_terminate_promptly_on_symlink_cycles_and_aliases() {
        use std::os::unix::fs::symlink;

        let dir = TempDir::new("unpacked-symlink-cycle");
        let (unpacked, baseline_bytes) = create_valid_unpacked_project(&dir, "cyclic.curvebook.d");

        // Create self-referential cycle, parent cycle inside a subdirectory, and repeated alias to `sheets`.
        symlink(&unpacked, unpacked.join("self_loop")).unwrap();
        let sub = unpacked.join("sub");
        fs::create_dir_all(&sub).unwrap();
        symlink(&unpacked, sub.join("parent_loop")).unwrap();
        symlink(unpacked.join("sheets"), unpacked.join("sheets_alias")).unwrap();

        let unpacked_clone = unpacked.clone();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let open_res = load_project_from_path(&unpacked_clone, false).map(|(_, b)| b);
            let dir_res = dir_size_bytes(&unpacked_clone);
            let _ = tx.send((open_res, dir_res));
        });
        let (open_res, dir_res) = rx.recv_timeout(Duration::from_secs(5)).expect("must terminate promptly without looping");
        assert_eq!(open_res.expect("open must succeed despite symlink cycles"), baseline_bytes);
        assert_eq!(dir_res.expect("dir_size_bytes must terminate promptly on cycles"), baseline_bytes);
    }

    #[test]
    fn unpacked_open_ignores_oversized_unrelated_subtree_while_dir_size_enforces_limits() {
        // 1. Deeply nested unrelated subtree (> MAX_DIR_SIZE_DEPTH).
        let deep_dir = TempDir::new("unpacked-deep-subtree");
        let (deep_unpacked, deep_baseline) = create_valid_unpacked_project(&deep_dir, "deep.curvebook.d");
        let mut cursor = deep_unpacked.join("untracked_deep");
        for level in 0..=MAX_DIR_SIZE_DEPTH {
            cursor = cursor.join(format!("lvl_{level}"));
        }
        fs::create_dir_all(&cursor).unwrap();
        fs::write(cursor.join("leaf.bin"), b"deep-payload").unwrap();

        let (loaded_deep, open_deep_bytes) = load_project_from_path(&deep_unpacked, false).expect("open must not walk deep untracked subtree");
        assert_eq!(loaded_deep.format_tag, "curvebook.d");
        assert_eq!(open_deep_bytes, deep_baseline);

        let depth_err = dir_size_bytes(&deep_unpacked).expect_err("dir_size_bytes must enforce MAX_DIR_SIZE_DEPTH");
        assert_eq!(depth_err.code, ErrorCode::ResourceLimit);

        // 2. High-entry-count unrelated subtree (> MAX_DIR_SIZE_ENTRIES).
        let wide_dir = TempDir::new("unpacked-wide-subtree");
        let (wide_unpacked, wide_baseline) = create_valid_unpacked_project(&wide_dir, "wide.curvebook.d");
        let wide_sub = wide_unpacked.join("untracked_wide");
        fs::create_dir_all(&wide_sub).unwrap();
        for idx in 0..=MAX_DIR_SIZE_ENTRIES {
            File::create(wide_sub.join(format!("f_{idx}"))).unwrap();
        }

        let (loaded_wide, open_wide_bytes) = load_project_from_path(&wide_unpacked, false).expect("open must not walk wide untracked subtree");
        assert_eq!(loaded_wide.format_tag, "curvebook.d");
        assert_eq!(open_wide_bytes, wide_baseline);

        let entries_err = dir_size_bytes(&wide_unpacked).expect_err("dir_size_bytes must enforce MAX_DIR_SIZE_ENTRIES");
        assert_eq!(entries_err.code, ErrorCode::ResourceLimit);
    }

    #[test]
    fn single_pass_open_and_save_fingerprints_match_and_avoid_redundant_disk_hash() {
        use curvebook_engine::{ExternalPathPolicy, Session, capture_project_fingerprint};

        use crate::common::{TempWorkspace, ok_cmd};

        let ws = TempWorkspace::new("single-pass-fp");
        let packed_abs = ws.workdir.join("study.curvebook");
        let unpacked_abs = ws.workdir.join("study.curvebook.d");

        // 1. Save & open both packed and unpacked under Unconstrained and Workdir policies:
        //    installed single-pass fingerprints must match `capture_project_fingerprint` bit-for-bit.
        let mut writer = Session::new();
        ok_cmd(&mut writer, "sheet.createData", json!({ "sheet_id": "d1", "title": "Data", "kind": "column", "rows": 2, "cols": 1 }));
        ok_cmd(&mut writer, "table.setCell", json!({ "sheet_id": "d1", "row": 0, "col": 0, "value": 10.0 }));
        ok_cmd(&mut writer, "project.save", json!({ "path": packed_abs.to_string_lossy() }));
        let packed_disk_fp = capture_project_fingerprint(&packed_abs, false).expect("packed fp on disk");
        assert_eq!(writer.file_fingerprint(), Some(&packed_disk_fp));

        ok_cmd(&mut writer, "project.save", json!({ "path": unpacked_abs.to_string_lossy() }));
        let unpacked_disk_fp = capture_project_fingerprint(&unpacked_abs, true).expect("unpacked fp on disk");
        assert_eq!(writer.file_fingerprint(), Some(&unpacked_disk_fp));

        for (policy, packed_arg, unpacked_arg) in [
            (ExternalPathPolicy::Unconstrained, packed_abs.to_string_lossy().into_owned(), unpacked_abs.to_string_lossy().into_owned()),
            (ExternalPathPolicy::workdir(&ws.workdir).expect("workdir"), String::from("study.curvebook"), String::from("study.curvebook.d")),
        ] {
            let mut s_packed = Session::new().with_path_policy(policy.clone());
            ok_cmd(&mut s_packed, "project.open", json!({ "path": packed_arg }));
            assert!(!s_packed.is_dirty());
            assert_eq!(s_packed.file_fingerprint(), Some(&packed_disk_fp));

            let mut s_unpacked = Session::new().with_path_policy(policy);
            ok_cmd(&mut s_unpacked, "project.open", json!({ "path": unpacked_arg }));
            assert!(!s_unpacked.is_dirty());
            assert_eq!(s_unpacked.file_fingerprint(), Some(&unpacked_disk_fp));
        }

        // 2. Deterministic proof of zero redundant disk read/hash (`AUD-10` / `CB-272`):
        //    overwrite disk with v2, then install v1's fingerprint directly via `set_file_path_with_fingerprint`.
        //    If the setter touched disk, it would overwrite v1's fingerprint with v2's (or `None` on missing path).
        ok_cmd(&mut writer, "table.setCell", json!({ "sheet_id": "d1", "row": 0, "col": 0, "value": 99.0 }));
        ok_cmd(&mut writer, "project.save", json!({ "path": packed_abs.to_string_lossy() }));
        let packed_v2_fp = capture_project_fingerprint(&packed_abs, false).expect("v2 fp");
        assert_ne!(packed_v2_fp, packed_disk_fp);

        let mut pinned = Session::new();
        pinned.set_file_path_with_fingerprint(Some(packed_abs.clone()), Some(packed_disk_fp.clone()), true);
        assert!(!pinned.is_dirty());
        assert_eq!(pinned.file_fingerprint(), Some(&packed_disk_fp), "must install provided fingerprint without rereading disk");

        // Saving with the pinned stale v1 fingerprint against v2 on disk must detect external modification.
        let conflict = pinned.execute("project.save", json!({ "path": packed_abs.to_string_lossy() })).expect_err("stale fp must conflict");
        assert_eq!(conflict.code, ErrorCode::Conflict);
        assert_eq!(conflict.details.as_ref().and_then(|d| d.get("conflict_kind")).and_then(|v| v.as_str()), Some("external_modification"));

        // Passing a missing path alongside Some(fp) also preserves `fp` verbatim without probing disk.
        let nonexistent = ws.workdir.join("never_created.curvebook");
        pinned.set_file_path_with_fingerprint(Some(nonexistent), Some(packed_disk_fp.clone()), true);
        assert_eq!(pinned.file_fingerprint(), Some(&packed_disk_fp));
    }

    #[test]
    fn concurrent_unpacked_engine_saves_and_external_modification_detection_across_policies() {
        use std::sync::{Arc, Barrier};

        use curvebook_engine::{ExternalPathPolicy, Session};

        use crate::common::{TempWorkspace, ok_cmd};

        let ws = TempWorkspace::new("concurrent-unpacked-engine");
        let packed_abs = ws.workdir.join("race.curvebook");
        let unpacked_abs = ws.workdir.join("race.curvebook.d");

        let mut seed = Session::new();
        ok_cmd(&mut seed, "sheet.createData", json!({ "sheet_id": "d1", "title": "Data", "kind": "column", "rows": 2, "cols": 1 }));
        ok_cmd(&mut seed, "table.setCell", json!({ "sheet_id": "d1", "row": 0, "col": 0, "value": 1.0 }));
        ok_cmd(&mut seed, "project.save", json!({ "path": packed_abs.to_string_lossy() }));
        ok_cmd(&mut seed, "project.save", json!({ "path": unpacked_abs.to_string_lossy() }));

        // 1. Under Workdir containment, open v1 -> external writer replaces packed & unpacked -> save conflicts without clobbering v2.
        let wd_policy = ExternalPathPolicy::workdir(&ws.workdir).expect("workdir");
        let mut wd_packed = Session::new().with_path_policy(wd_policy.clone());
        ok_cmd(&mut wd_packed, "project.open", json!({ "path": "race.curvebook" }));
        let mut wd_unpacked = Session::new().with_path_policy(wd_policy);
        ok_cmd(&mut wd_unpacked, "project.open", json!({ "path": "race.curvebook.d" }));

        ok_cmd(&mut seed, "table.setCell", json!({ "sheet_id": "d1", "row": 0, "col": 0, "value": 222.0 }));
        ok_cmd(&mut seed, "project.save", json!({ "path": packed_abs.to_string_lossy() }));
        ok_cmd(&mut seed, "project.save", json!({ "path": unpacked_abs.to_string_lossy() }));
        let packed_v2_bytes = fs::read(&packed_abs).unwrap();
        let unpacked_v2_doc = fs::read(unpacked_abs.join("document.json")).unwrap();

        ok_cmd(&mut wd_packed, "table.setCell", json!({ "sheet_id": "d1", "row": 0, "col": 0, "value": 333.0 }));
        let err_p = wd_packed.execute("project.save", json!({ "path": "race.curvebook" })).expect_err("packed race must conflict");
        assert_eq!(err_p.code, ErrorCode::Conflict);
        assert_eq!(err_p.details.as_ref().and_then(|d| d.get("conflict_kind")).and_then(|v| v.as_str()), Some("external_modification"));
        assert_eq!(fs::read(&packed_abs).unwrap(), packed_v2_bytes);

        ok_cmd(&mut wd_unpacked, "table.setCell", json!({ "sheet_id": "d1", "row": 0, "col": 0, "value": 444.0 }));
        let err_u = wd_unpacked.execute("project.save", json!({ "path": "race.curvebook.d" })).expect_err("unpacked race must conflict");
        assert_eq!(err_u.code, ErrorCode::Conflict);
        assert_eq!(err_u.details.as_ref().and_then(|d| d.get("conflict_kind")).and_then(|v| v.as_str()), Some("external_modification"));
        assert_eq!(fs::read(unpacked_abs.join("document.json")).unwrap(), unpacked_v2_doc);

        // 2. Concurrent engine unpacked saves targeting the same `.curvebook.d` serialize cleanly via per-directory write lock.
        let target_str = Arc::new(unpacked_abs.to_string_lossy().into_owned());
        let barrier = Arc::new(Barrier::new(4));
        let mut handles = Vec::new();
        for tid in 0_usize..4 {
            let p = Arc::clone(&target_str);
            let b = Arc::clone(&barrier);
            handles.push(std::thread::spawn(move || {
                let mut s = Session::new();
                ok_cmd(&mut s, "project.new", json!({ "title": format!("Thread {tid}") }));
                ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": format!("d_{tid}"), "title": "T", "kind": "column", "rows": 2, "cols": 1 }));
                ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": format!("d_{tid}"), "row": 0, "col": 0, "value": (tid + 1) as f64 }));
                b.wait();
                for _ in 0..3 {
                    s.execute("project.save", json!({ "path": p.as_str(), "overwrite": true }))?;
                }
                Ok::<(), curvebook_engine::EngineError>(())
            }));
        }
        for h in handles {
            h.join().expect("thread must not panic").expect("concurrent engine unpacked save must succeed");
        }
        assert!(!unpacked_abs.join(".curvebook.tx").exists());
        let mut verify = Session::new();
        ok_cmd(&mut verify, "project.open", json!({ "path": unpacked_abs.to_string_lossy() }));
        assert!(verify.file_fingerprint().is_some());
    }

    #[test]
    fn workdir_confined_format_and_write_guard_helpers_reject_symlink_escapes_and_toctou_swaps() {
        use curvebook_doc::{CURRENT_SCHEMA_VERSION, ProjectDocument};
        use curvebook_format::{ZipWriter, save_project_bytes, save_project_file, save_project_unpacked_dir};

        use crate::common::TempWorkspace;

        let ws = TempWorkspace::new("cb308-confined-helpers");
        let sub = ws.workdir.join("sub");
        fs::create_dir_all(sub.join("plain_dir")).unwrap();

        let doc = ProjectDocument::new("Confined Study").expect("doc");
        save_project_file(&sub.join("valid.curvebook"), &doc).expect("save valid archive");
        save_project_unpacked_dir(&doc, &sub.join("valid.curvebook.d")).expect("save valid unpacked");
        fs::write(sub.join("data.csv"), "X,Y\n1,10\n2,20\n").unwrap();
        fs::write(sub.join("disguised.csv"), save_project_bytes(&doc).expect("archive bytes")).unwrap();

        let future_manifest = format!(r#"{{"format_magic":"curvebook-archive","schema_version":{}}}"#, CURRENT_SCHEMA_VERSION + 1);
        let mut zip = ZipWriter::new();
        zip.add_file("manifest.json", future_manifest.as_bytes().to_vec()).expect("add manifest");
        fs::write(sub.join("newer.curvebook"), zip.finish().expect("finish zip")).unwrap();
        fs::create_dir_all(sub.join("newer.curvebook.d")).unwrap();
        fs::write(sub.join("newer.curvebook.d/manifest.json"), &future_manifest).unwrap();

        assert_confined_helpers_allow_valid_subpaths(&ws.workdir);
        assert_confined_helpers_reject_external_policy();

        #[cfg(unix)]
        assert_confined_helpers_reject_symlinks_and_toctou(&ws.workdir, &ws.outside, &doc);
    }

    fn assert_confined_helpers_allow_valid_subpaths(workdir: &std::path::Path) {
        use curvebook_engine::services::{
            import_registered_path_with_policy, load_project_with_policy, resolve_open_importer_with_policy,
            resolve_project_save_exporter_with_policy,
        };
        use curvebook_engine::{ExternalPathPolicy, WriteTargetKind};
        use curvebook_format::registry::{FormatRegistry, ImportOptions, ImportPayload};

        let wd = ExternalPathPolicy::workdir(workdir).expect("workdir policy");
        let reg = FormatRegistry::default_registry();

        assert!(wd.is_dir("sub/plain_dir").expect("is_dir plain"));
        assert!(!wd.is_dir("sub/data.csv").expect("is_dir file"));
        assert!(!wd.is_dir("sub/missing.csv").expect("is_dir missing"));
        assert!(wd.is_unpacked_project_dir("sub/valid.curvebook.d").expect("unpacked dir"));
        assert!(!wd.is_unpacked_project_dir("sub/plain_dir").expect("plain not unpacked"));
        assert!(wd.is_unpacked_project_path("sub/new_target.curvebook.d").expect("suffix path"));

        assert!(wd.ensure_existing_archive_not_newer("sub/valid.curvebook").is_ok());
        assert!(wd.ensure_existing_archive_not_newer("sub/missing.curvebook").is_ok());
        assert_eq!(wd.ensure_existing_archive_not_newer("sub/newer.curvebook").expect_err("newer archive").code, ErrorCode::UnsupportedVersion);
        assert_eq!(
            wd.ensure_existing_native_target_not_newer("sub/newer.curvebook.d", true).expect_err("newer unpacked").code,
            ErrorCode::UnsupportedVersion
        );

        assert_eq!(
            wd.guard_non_project_write_target("sub/disguised.csv", WriteTargetKind::Export("csv"), None).expect_err("disguised archive").code,
            ErrorCode::BadInput
        );
        assert_eq!(
            wd.guard_non_project_write_target("sub/valid.curvebook.d", WriteTargetKind::Export("csv"), None).expect_err("unpacked overwrite").code,
            ErrorCode::BadInput
        );
        assert_eq!(
            wd.guard_non_project_write_target("sub/valid.curvebook", WriteTargetKind::TemplateArchive, None).expect_err("template over project").code,
            ErrorCode::BadInput
        );
        assert!(wd.guard_non_project_write_target("sub/fresh.csv", WriteTargetKind::Export("csv"), None).is_ok());

        let imp_unpacked = resolve_open_importer_with_policy(&wd, &reg, None, "sub/valid.curvebook.d", true).expect("resolve unpacked");
        assert_eq!(imp_unpacked.descriptor().id, "curvebook.d");
        let (unpacked_payload, unpacked_bytes) =
            import_registered_path_with_policy(&wd, imp_unpacked, "sub/valid.curvebook.d", &ImportOptions::default()).expect("import unpacked");
        assert!(unpacked_bytes.is_none() && matches!(unpacked_payload, ImportPayload::Report(_)));

        let imp_csv = resolve_open_importer_with_policy(&wd, &reg, None, "sub/data.csv", true).expect("resolve csv");
        assert_eq!(imp_csv.descriptor().id, "csv");
        let (_, csv_bytes) = import_registered_path_with_policy(&wd, imp_csv, "sub/data.csv", &ImportOptions::default()).expect("import csv");
        assert!(csv_bytes.is_some());

        assert_eq!(
            resolve_project_save_exporter_with_policy(&wd, &reg, None, "sub/valid.curvebook.d").expect("save unpacked").descriptor().id,
            "curvebook.d"
        );
        assert_eq!(
            resolve_project_save_exporter_with_policy(&wd, &reg, None, "sub/plain_dir").err().expect("plain dir save").code,
            ErrorCode::BadInput
        );

        let (loaded_unpacked, bytes_u) = load_project_with_policy(&wd, "sub/valid.curvebook.d", false, None).expect("load unpacked");
        assert_eq!(loaded_unpacked.format_tag, "curvebook.d");
        assert!(bytes_u > 0);
        let (loaded_csv, bytes_c) = load_project_with_policy(&wd, "sub/data.csv", true, None).expect("load csv");
        assert_eq!(loaded_csv.format_tag, "csv");
        assert!(bytes_c > 0);
        assert_eq!(load_project_with_policy(&wd, "sub/data.csv", false, None).expect_err("csv rejected").code, ErrorCode::UnsupportedFormat);
    }

    fn assert_confined_helpers_reject_external_policy() {
        use curvebook_engine::services::{import_registered_path_with_policy, load_project_with_policy, resolve_open_importer_with_policy};
        use curvebook_engine::{ExternalPathPolicy, WriteTargetKind};
        use curvebook_format::registry::{FormatRegistry, ImportOptions};

        let reject = ExternalPathPolicy::RejectExternal;
        let reg = FormatRegistry::default_registry();
        let imp_unpacked = reg.importer_by_format("curvebook.d").expect("unpacked importer");

        assert_eq!(reject.is_dir("sub/plain_dir").expect_err("reject is_dir").code, ErrorCode::PathEscape);
        assert_eq!(reject.is_unpacked_project_path("sub/valid.curvebook.d").expect_err("reject unpacked").code, ErrorCode::PathEscape);
        assert_eq!(reject.ensure_existing_archive_not_newer("sub/valid.curvebook").expect_err("reject newer").code, ErrorCode::PathEscape);
        assert_eq!(
            reject.guard_non_project_write_target("sub/fresh.csv", WriteTargetKind::Export("csv"), None).expect_err("reject guard").code,
            ErrorCode::PathEscape
        );
        assert_eq!(
            resolve_open_importer_with_policy(&reject, &reg, None, "sub/data.csv", true).err().expect("reject imp").code,
            ErrorCode::PathEscape
        );
        assert_eq!(
            import_registered_path_with_policy(&reject, imp_unpacked, "sub/valid.curvebook.d", &ImportOptions::default())
                .expect_err("reject import")
                .code,
            ErrorCode::PathEscape
        );
        assert_eq!(load_project_with_policy(&reject, "sub/valid.curvebook", false, None).expect_err("reject load").code, ErrorCode::PathEscape);
    }

    #[cfg(unix)]
    fn assert_confined_helpers_reject_symlinks_and_toctou(
        workdir: &std::path::Path,
        outside: &std::path::Path,
        doc: &curvebook_doc::ProjectDocument,
    ) {
        use std::os::unix::fs::symlink;

        use curvebook_engine::services::{
            import_registered_path_with_policy, load_project_with_policy, resolve_open_importer_with_policy,
            resolve_project_save_exporter_with_policy,
        };
        use curvebook_engine::{ExternalPathPolicy, WriteTargetKind};
        use curvebook_format::registry::{FormatRegistry, ImportOptions};
        use curvebook_format::{save_project_file, save_project_unpacked_dir};

        let outside_dir = outside.join("outside_dir");
        fs::create_dir_all(&outside_dir).unwrap();
        let outside_archive = outside.join("secret.curvebook");
        let outside_unpacked = outside.join("secret.curvebook.d");
        let outside_csv = outside.join("secret.csv");
        save_project_file(&outside_archive, doc).expect("save outside archive");
        save_project_unpacked_dir(doc, &outside_unpacked).expect("save outside unpacked");
        fs::write(&outside_csv, "X,Y\n9,999\n").unwrap();

        symlink(&outside_archive, workdir.join("sym_archive.curvebook")).unwrap();
        symlink(&outside_unpacked, workdir.join("sym_unpacked.curvebook.d")).unwrap();
        symlink(&outside_csv, workdir.join("sym_csv.csv")).unwrap();
        symlink(&outside_dir, workdir.join("sym_dir")).unwrap();
        symlink(outside, workdir.join("sym_parent")).unwrap();

        let wd = ExternalPathPolicy::workdir(workdir).expect("workdir policy");
        let reg = FormatRegistry::default_registry();
        let imp_unpacked = reg.importer_by_format("curvebook.d").expect("unpacked importer");
        let imp_csv = reg.importer_by_format("csv").expect("csv importer");

        for esc in ["sym_dir", "sym_unpacked.curvebook.d", "sym_csv.csv", "sym_parent/new.curvebook.d", "../outside/secret.csv"] {
            assert_eq!(wd.is_dir(esc).expect_err(esc).code, ErrorCode::PathEscape, "is_dir({esc})");
            assert_eq!(wd.is_unpacked_project_path(esc).expect_err(esc).code, ErrorCode::PathEscape, "is_unpacked_project_path({esc})");
            assert_eq!(resolve_open_importer_with_policy(&wd, &reg, None, esc, true).err().expect(esc).code, ErrorCode::PathEscape);
            assert_eq!(resolve_project_save_exporter_with_policy(&wd, &reg, None, esc).err().expect(esc).code, ErrorCode::PathEscape);
        }

        assert_eq!(wd.ensure_existing_archive_not_newer("sym_archive.curvebook").expect_err("sym archive").code, ErrorCode::PathEscape);
        assert_eq!(
            wd.ensure_existing_native_target_not_newer("sym_unpacked.curvebook.d", true).expect_err("sym unpacked").code,
            ErrorCode::PathEscape
        );
        assert_eq!(
            wd.guard_non_project_write_target("sym_csv.csv", WriteTargetKind::Export("csv"), None).expect_err("sym write guard").code,
            ErrorCode::PathEscape
        );
        assert_eq!(
            wd.guard_non_project_write_target("sym_parent/out.csv", WriteTargetKind::Export("csv"), None).expect_err("sym parent guard").code,
            ErrorCode::PathEscape
        );
        assert_eq!(
            import_registered_path_with_policy(&wd, imp_unpacked, "sym_unpacked.curvebook.d", &ImportOptions::default())
                .expect_err("sym import unpacked")
                .code,
            ErrorCode::PathEscape
        );
        assert_eq!(
            import_registered_path_with_policy(&wd, imp_csv, "sym_csv.csv", &ImportOptions::default()).expect_err("sym import csv").code,
            ErrorCode::PathEscape
        );
        assert_eq!(load_project_with_policy(&wd, "sym_archive.curvebook", false, None).expect_err("sym load archive").code, ErrorCode::PathEscape);
        assert_eq!(
            load_project_with_policy(&wd, "sym_unpacked.curvebook.d", false, None).expect_err("sym load unpacked").code,
            ErrorCode::PathEscape
        );

        assert_confined_helpers_catch_toctou_swaps(&wd, workdir, &outside_archive, &outside_unpacked, doc);
    }

    #[cfg(unix)]
    fn assert_confined_helpers_catch_toctou_swaps(
        wd: &curvebook_engine::ExternalPathPolicy,
        workdir: &std::path::Path,
        outside_archive: &std::path::Path,
        outside_unpacked: &std::path::Path,
        doc: &curvebook_doc::ProjectDocument,
    ) {
        use std::os::unix::fs::symlink;

        use curvebook_engine::WriteTargetKind;
        use curvebook_engine::services::{import_registered_path_with_policy, load_project_with_policy, resolve_open_importer_with_policy};
        use curvebook_format::registry::{FormatRegistry, ImportOptions};
        use curvebook_format::{save_project_file, save_project_unpacked_dir};

        let reg = FormatRegistry::default_registry();
        let imp_unpacked = reg.importer_by_format("curvebook.d").expect("unpacked importer");

        // Simulate TOCTOU race: canonicalize valid inside paths first, then swap them to escaping symlinks.
        let sub = workdir.join("sub");
        let race_archive = sub.join("race.curvebook");
        let race_unpacked = sub.join("race.curvebook.d");
        save_project_file(&race_archive, doc).expect("seed race archive");
        save_project_unpacked_dir(doc, &race_unpacked).expect("seed race unpacked");
        let pre_resolved_archive = fs::canonicalize(&race_archive).unwrap().to_string_lossy().into_owned();
        let pre_resolved_unpacked = fs::canonicalize(&race_unpacked).unwrap().to_string_lossy().into_owned();

        fs::remove_file(&race_archive).unwrap();
        fs::remove_dir_all(&race_unpacked).unwrap();
        symlink(outside_archive, &race_archive).unwrap();
        symlink(outside_unpacked, &race_unpacked).unwrap();

        assert_eq!(
            resolve_open_importer_with_policy(wd, &reg, None, &pre_resolved_archive, true).err().expect("toctou imp").code,
            ErrorCode::PathEscape
        );
        assert_eq!(
            import_registered_path_with_policy(wd, imp_unpacked, &pre_resolved_unpacked, &ImportOptions::default()).expect_err("toctou import").code,
            ErrorCode::PathEscape
        );
        assert_eq!(load_project_with_policy(wd, &pre_resolved_archive, false, None).expect_err("toctou load archive").code, ErrorCode::PathEscape);
        assert_eq!(load_project_with_policy(wd, &pre_resolved_unpacked, false, None).expect_err("toctou load unpacked").code, ErrorCode::PathEscape);
        assert_eq!(
            wd.ensure_existing_native_target_not_newer(&pre_resolved_archive, false).expect_err("toctou newer archive").code,
            ErrorCode::PathEscape
        );
        assert_eq!(
            wd.ensure_existing_native_target_not_newer(&pre_resolved_unpacked, true).expect_err("toctou newer unpacked").code,
            ErrorCode::PathEscape
        );
        assert_eq!(
            wd.guard_non_project_write_target(&pre_resolved_archive, WriteTargetKind::TemplateArchive, None).expect_err("toctou guard").code,
            ErrorCode::PathEscape
        );
    }
}
