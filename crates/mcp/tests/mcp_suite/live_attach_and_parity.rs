//! Integration tests for MCP format parity, live-attach `doc_inspect` enrichment,
//! live-attach `command_batch` delegation, direct desktop `doc.export` writes,
//! and control-channel auth response ID validation.

use std::fs;
use std::sync::Arc;

use curvebook_doc::{CellCoord, CellValue, SheetId};
use curvebook_engine::{Caller, Session};
use curvebook_format::{ZipWriter, save_project_file};
use curvebook_mcp::{ContentBlock, McpServerState, call_tool, list_tools};
use curvebook_platform::sync::Mutex;
use serde_json::{Value, json};

use super::common::{
    RecordedCalls, TempDir, TestResult, ToolCallCase, ToolExpect, call_err_json, call_ok_json, decode_base64, encode_base64, noop_check,
    rpc_roundtrip, run_command_steps, run_tool_cases,
};

fn read_y_cell(state: &McpServerState, sheet_id: &str, row: usize, col: usize) -> Option<f64> {
    let sheet = state.session().document().data_sheet(&SheetId::new(sheet_id))?;
    match sheet.archetype.data_cell(CellCoord::new(row, col, 0))?.value {
        CellValue::Number(v) => Some(v),
        _ => None,
    }
}

fn push_u16_be(buf: &mut Vec<u8>, v: u16) {
    buf.extend_from_slice(&v.to_be_bytes());
}

fn push_i16_be(buf: &mut Vec<u8>, v: i16) {
    buf.extend_from_slice(&v.to_be_bytes());
}

fn push_u32_be(buf: &mut Vec<u8>, v: u32) {
    buf.extend_from_slice(&v.to_be_bytes());
}

fn write_bytes_at(buf: &mut [u8], offset: usize, src: &[u8]) {
    if let Some(slot) = buf.get_mut(offset..offset.saturating_add(src.len())) {
        slot.copy_from_slice(src);
    }
}

fn build_minimal_test_ttf(ps_name: &str) -> Vec<u8> {
    let num_glyphs: u16 = 96;
    let (mut glyf, mut loca) = (Vec::new(), Vec::new());
    for gid in 0..num_glyphs {
        push_u16_be(&mut loca, u16::try_from(glyf.len() / 2).unwrap_or(u16::MAX));
        if gid != 1 {
            for v in [1i16, 50, 0, 500, 700] {
                push_i16_be(&mut glyf, v);
            }
            push_u16_be(&mut glyf, 3);
            push_u16_be(&mut glyf, 0);
            glyf.extend_from_slice(&[0x01, 0x01, 0x01, 0x01]);
            for dx in [50i16, 0, 450, 0] {
                push_i16_be(&mut glyf, dx);
            }
            for dy in [0i16, 700, 0, -700] {
                push_i16_be(&mut glyf, dy);
            }
            if !glyf.len().is_multiple_of(2) {
                glyf.push(0);
            }
        }
    }
    push_u16_be(&mut loca, u16::try_from(glyf.len() / 2).unwrap_or(u16::MAX));

    let mut hmtx = Vec::with_capacity(usize::from(num_glyphs) * 4);
    for _ in 0..num_glyphs {
        push_u16_be(&mut hmtx, 556);
        push_i16_be(&mut hmtx, 50);
    }
    let mut head = vec![0u8; 54];
    for (off, b) in [
        (0usize, 0x0001_0000u32.to_be_bytes().as_slice()),
        (4, &0x0001_0000u32.to_be_bytes()),
        (12, &0x5F0F_3CF5u32.to_be_bytes()),
        (16, &0x000Bu16.to_be_bytes()),
        (18, &1000u16.to_be_bytes()),
        (36, &[0, 50, 0, 0, 1, 244, 2, 188]),
        (46, &8u16.to_be_bytes()),
        (48, &2i16.to_be_bytes()),
    ] {
        write_bytes_at(&mut head, off, b);
    }
    let mut hhea = vec![0u8; 36];
    for (off, b) in [
        (0usize, 0x0001_0000u32.to_be_bytes().as_slice()),
        (4, &800i16.to_be_bytes()),
        (6, &(-200i16).to_be_bytes()),
        (8, &100i16.to_be_bytes()),
        (10, &556u16.to_be_bytes()),
        (18, &1i16.to_be_bytes()),
        (34, &num_glyphs.to_be_bytes()),
    ] {
        write_bytes_at(&mut hhea, off, b);
    }
    let mut maxp = vec![0u8; 32];
    write_bytes_at(&mut maxp, 0, &0x0001_0000u32.to_be_bytes());
    write_bytes_at(&mut maxp, 4, &num_glyphs.to_be_bytes());
    write_bytes_at(&mut maxp, 6, &4u16.to_be_bytes());
    write_bytes_at(&mut maxp, 8, &1u16.to_be_bytes());
    let mut os2 = vec![0u8; 96];
    for (off, b) in [
        (0usize, 4u16.to_be_bytes().as_slice()),
        (2, &556i16.to_be_bytes()),
        (4, &400u16.to_be_bytes()),
        (6, &5u16.to_be_bytes()),
        (62, &0x0040u16.to_be_bytes()),
        (64, &32u16.to_be_bytes()),
        (66, &126u16.to_be_bytes()),
        (68, &800i16.to_be_bytes()),
        (70, &(-200i16).to_be_bytes()),
        (88, &700i16.to_be_bytes()),
    ] {
        write_bytes_at(&mut os2, off, b);
    }

    let segments: [(u16, u16, i16); 2] = [(32, 126, -31), (0xFFFF, 0xFFFF, 1)];
    let mut sub = Vec::new();
    for v in [4u16, 32, 0, 4, 4, 1, 0] {
        push_u16_be(&mut sub, v);
    }
    for &(_, end, _) in &segments {
        push_u16_be(&mut sub, end);
    }
    push_u16_be(&mut sub, 0);
    for &(start, _, _) in &segments {
        push_u16_be(&mut sub, start);
    }
    for &(_, _, delta) in &segments {
        push_i16_be(&mut sub, delta);
    }
    for _ in 0..segments.len() {
        push_u16_be(&mut sub, 0);
    }
    let mut cmap = Vec::new();
    for v in [0u16, 1, 3, 1] {
        push_u16_be(&mut cmap, v);
    }
    push_u32_be(&mut cmap, 12);
    cmap.extend_from_slice(&sub);

    let (mut str_buf, mut records) = (Vec::new(), Vec::new());
    for (name_id, text) in [(1u16, "AuditEmbed"), (6, ps_name)] {
        let start = u16::try_from(str_buf.len()).unwrap_or(0);
        for unit in text.encode_utf16() {
            push_u16_be(&mut str_buf, unit);
        }
        records.push((name_id, u16::try_from(str_buf.len()).unwrap_or(0).saturating_sub(start), start));
    }
    let mut name = Vec::new();
    push_u16_be(&mut name, 0);
    push_u16_be(&mut name, u16::try_from(records.len()).unwrap_or(0));
    push_u16_be(&mut name, 6u16 + u16::try_from(records.len()).unwrap_or(0) * 12);
    for (name_id, len, off) in records {
        for v in [3u16, 1, 0x0409, name_id, len, off] {
            push_u16_be(&mut name, v);
        }
    }
    name.extend_from_slice(&str_buf);

    let mut post = vec![0u8; 32];
    write_bytes_at(&mut post, 0, &0x0003_0000u32.to_be_bytes());

    let tables: [([u8; 4], Vec<u8>); 10] = [
        (*b"OS/2", os2),
        (*b"cmap", cmap),
        (*b"glyf", glyf),
        (*b"head", head),
        (*b"hhea", hhea),
        (*b"hmtx", hmtx),
        (*b"loca", loca),
        (*b"maxp", maxp),
        (*b"name", name),
        (*b"post", post),
    ];
    let num_tables = u16::try_from(tables.len()).unwrap_or(10);
    let mut font = Vec::new();
    push_u32_be(&mut font, 0x0001_0000);
    for v in [num_tables, 128, 3, num_tables * 16 - 128] {
        push_u16_be(&mut font, v);
    }
    let mut cur_offset = 12 + tables.len() * 16;
    for (tag, data) in &tables {
        font.extend_from_slice(tag);
        push_u32_be(&mut font, 0);
        push_u32_be(&mut font, u32::try_from(cur_offset).unwrap_or(0));
        push_u32_be(&mut font, u32::try_from(data.len()).unwrap_or(0));
        cur_offset += (data.len() + 3) & !3;
    }
    for (_, data) in &tables {
        font.extend_from_slice(data);
        while !font.len().is_multiple_of(4) {
            font.push(0);
        }
    }
    font
}

#[test]
fn schema_open_file_docs_url_append_and_export_parity() -> TestResult {
    let tools = list_tools();
    let open_file = tools.iter().find(|t| t.name == "open_file").ok_or("missing open_file tool")?;
    let expected_open_docs =
        format!("manual/v{}.{}/registry/mcp-tools.html#mcp-tool-open_file", env!("CARGO_PKG_VERSION_MAJOR"), env!("CARGO_PKG_VERSION_MINOR"));
    assert!(open_file.description.contains(&expected_open_docs), "open_file must link to {expected_open_docs}: {}", open_file.description);
    let append_desc = open_file.input_schema.pointer("/properties/append/description").and_then(Value::as_str).ok_or("missing append desc")?;
    for needle in ["CSV", "TSV", ".pzfx", ".prism"] {
        assert!(append_desc.contains(needle), "open_file.append missing '{needle}': {append_desc}");
    }

    let export = tools.iter().find(|t| t.name == "export_file").ok_or("missing export_file tool")?;
    let format_enum: Vec<&str> = export
        .input_schema
        .pointer("/properties/format/enum")
        .and_then(Value::as_array)
        .ok_or("missing enum")?
        .iter()
        .filter_map(Value::as_str)
        .collect();
    for expected in ["svg", "pdf", "emf", "png", "tiff", "csv", "tsv", "json"] {
        assert!(format_enum.contains(&expected), "export.format enum missing '{expected}': {format_enum:?}");
    }
    let pdf_ver_enum: Vec<&str> = export
        .input_schema
        .pointer("/properties/pdf_version/enum")
        .and_then(Value::as_array)
        .ok_or("missing pdf_version")?
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert_eq!((pdf_ver_enum, export.input_schema.pointer("/properties/ttf_font/type")), (vec!["1.4", "1.7"], Some(&json!("string"))));
    let tab_id_desc = export.input_schema.pointer("/properties/tab_id/description").and_then(Value::as_str).ok_or("missing tab_id desc")?;
    assert!(tab_id_desc.contains("when supplied") && !tab_id_desc.contains("when omitted"));
    Ok(())
}

#[test]
fn live_control_auth_resp_id_mismatch_rejected_over_tcp() -> TestResult {
    use std::io::{BufRead, BufReader, ErrorKind, Write};
    use std::net::{TcpListener, TcpStream};
    use std::thread;
    use std::time::Duration;

    let listener = match TcpListener::bind("127.0.0.1:0") {
        Ok(l) => l,
        Err(err) if err.kind() == ErrorKind::PermissionDenied => return Ok(()),
        Err(err) => return Err(format!("bind loopback: {err}")),
    };
    let probe_addr = listener.local_addr().map_err(|e| format!("local_addr: {e}"))?;
    let port = probe_addr.port();
    match TcpStream::connect_timeout(&probe_addr, Duration::from_millis(200)) {
        Ok(stream) => {
            drop(stream);
            let _ = listener.accept();
        }
        Err(err) if err.kind() == ErrorKind::PermissionDenied => return Ok(()),
        Err(err) => return Err(format!("probe connect: {err}")),
    }

    let handle = thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut reader = BufReader::new(stream.try_clone().expect("clone"));
            let mut line = String::new();
            let _ = reader.read_line(&mut line);
            let resp = json!({ "id": "wrong-auth-id", "ok": true, "result": { "authenticated": true } });
            let _ = stream.write_all(format!("{resp}\n").as_bytes());
            let _ = stream.flush();
        }
    });

    let mut state = McpServerState::with_control_port(port)?.with_control_token("test-token-000123")?;
    let err = call_err_json(
        &mut state,
        "command_run",
        json!({ "command_id": "sheet.createData", "params": { "sheet_id": "big", "title": "x".repeat(40 * 1024) } }),
    )?;
    assert_eq!(err["code"], json!("corrupt_data"), "expected corrupt_data: {err}");
    assert!(err["message"].as_str().is_some_and(|m| m.contains("mismatched control auth response id")));
    let _ = handle.join();
    Ok(())
}

#[test]
fn headless_open_file_append_prism_and_pzfx_preserves_sheets_file_path_and_undo() -> TestResult {
    let dir = TempDir::new_canonical("cb_audit_append_prism_pzfx")?;
    let (seed_csv, proj_path, pzfx_path, prism_path) =
        (dir.child("base.csv"), dir.child("study.curvebook"), dir.child("extra.pzfx"), dir.child("bundle.prism"));

    fs::write(&seed_csv, "X,Y\n1,10\n2,20\n").map_err(|e| format!("write csv: {e}"))?;
    fs::write(
        &pzfx_path,
        r#"<PrismFile><Title>PZFX Append</Title><Table ID="pzfx_tbl" TableType="XY"><Title>Dose Curve</Title><XColumn><Title>X</Title><Subcolumn><d>1</d><d>2</d></Subcolumn></XColumn><YColumn><Title>Y</Title><Subcolumn><d>100</d><d>200</d></Subcolumn></YColumn></Table></PrismFile>"#,
    )
    .map_err(|e| format!("write pzfx: {e}"))?;

    let mut zip = ZipWriter::new();
    zip.add_file("imported_table.csv", b"X,Y\n5,50\n6,60\n".to_vec()).map_err(|e| format!("zip add: {e}"))?;
    fs::write(&prism_path, zip.finish().map_err(|e| format!("zip finish: {e}"))?).map_err(|e| format!("write prism: {e}"))?;

    let mut seed = McpServerState::new();
    call_ok_json(&mut seed, "open_file", json!({ "path": seed_csv.display().to_string() }))?;
    save_project_file(&proj_path, seed.session().document()).map_err(|e| format!("save project: {e}"))?;

    let mut state = McpServerState::new();
    run_tool_cases(
        &mut state,
        &[
            ToolCallCase {
                label: "enable",
                tool: "enable_toolset",
                args: json!({ "groups": ["table", "edit"] }),
                expect: ToolExpect::Ok,
                check: noop_check,
            },
            ToolCallCase {
                label: "open_proj",
                tool: "open_file",
                args: json!({ "path": proj_path.display().to_string() }),
                expect: ToolExpect::Ok,
                check: noop_check,
            },
        ],
    )?;
    assert_eq!(state.session().file_path(), Some(proj_path.as_path()));
    assert!(!state.session().is_dirty());

    call_ok_json(&mut state, "table_set_cell", json!({ "sheet_id": "base", "row": 0, "col": 0, "value": 99.0 }))?;
    assert_eq!(read_y_cell(&state, "base", 0, 0), Some(99.0));

    for (path, fmt, count) in [(&pzfx_path, "pzfx", 2), (&prism_path, "prism", 3)] {
        let res = call_ok_json(&mut state, "open_file", json!({ "path": path.display().to_string(), "append": true }))?;
        assert_eq!((&res["opened"], &res["format"], &res["total_sheet_count"]), (&json!(true), &json!(fmt), &json!(count)));
        assert_eq!(state.session().file_path(), Some(proj_path.as_path()));
        assert!(state.session().is_dirty());
        assert_eq!(read_y_cell(&state, "base", 0, 0), Some(99.0));
    }

    call_ok_json(&mut state, "edit_undo", json!({}))?;
    assert_eq!((state.session().document().total_sheet_count(), state.session().file_path()), (2, Some(proj_path.as_path())));
    call_ok_json(&mut state, "edit_undo", json!({}))?;
    assert_eq!(
        (state.session().document().total_sheet_count(), read_y_cell(&state, "base", 0, 0), state.session().file_path()),
        (1, Some(99.0), Some(proj_path.as_path()))
    );
    call_ok_json(&mut state, "edit_undo", json!({}))?;
    assert_eq!(read_y_cell(&state, "base", 0, 0), Some(10.0));
    Ok(())
}

#[test]
fn headless_open_file_append_curvebook_unpacked_and_template_routes_to_project_merge() -> TestResult {
    let dir = TempDir::new_canonical("cb_s10_append_curvebook")?;
    let (seed_csv, base_proj, extra_proj, unpacked_dir, tpl_path) = (
        dir.child("base.csv"),
        dir.child("base_study.curvebook"),
        dir.child("cohort_b.curvebook"),
        dir.child("cohort_c.curvebook.d"),
        dir.child("cohort_tpl.cbtemplate"),
    );
    fs::write(&seed_csv, "X,Y\n1,10\n2,20\n").map_err(|e| format!("write base csv: {e}"))?;

    let mut seed = McpServerState::new();
    call_ok_json(&mut seed, "open_file", json!({ "path": seed_csv.display().to_string() }))?;
    save_project_file(&base_proj, seed.session().document()).map_err(|e| format!("save base: {e}"))?;

    let mut extra = McpServerState::new();
    call_ok_json(&mut extra, "open_file", json!({ "path": seed_csv.display().to_string(), "title": "Cohort B" }))?;
    save_project_file(&extra_proj, extra.session().document()).map_err(|e| format!("save extra: {e}"))?;
    curvebook_format::save_project_unpacked_dir(extra.session().document(), &unpacked_dir).map_err(|e| format!("save unpacked: {e}"))?;
    curvebook_format::save_template_file(&tpl_path, extra.session().document()).map_err(|e| format!("save template: {e}"))?;

    let mut state = McpServerState::new();
    call_ok_json(&mut state, "enable_toolset", json!({ "groups": ["edit"] }))?;
    call_ok_json(&mut state, "open_file", json!({ "path": base_proj.display().to_string() }))?;
    assert_eq!(state.session().file_path(), Some(base_proj.as_path()));

    for (idx, (path, fmt, count)) in
        [(&extra_proj, "curvebook", 2), (&unpacked_dir, "curvebook.d", 3), (&tpl_path, "cbtemplate", 4)].into_iter().enumerate()
    {
        let res = call_ok_json(&mut state, "open_file", json!({ "path": path.display().to_string(), "append": true }))?;
        assert_eq!((&res["merged"], &res["format"], &res["total_sheet_count"]), (&json!(true), &json!(fmt), &json!(count)));
        if idx == 0 {
            assert_eq!((&res["opened"], &res["source_label"]), (&json!(true), &json!("cohort_b.curvebook")));
            assert!(state.session().document().data_sheets[0].origin.is_none());
            assert_eq!(state.session().document().data_sheets[1].origin.as_ref().map(|o| o.source_label.as_str()), Some("cohort_b.curvebook"));
        } else {
            assert_eq!(state.session().document().data_sheets[idx + 1].origin.as_ref().map(|o| o.source_format.as_str()), Some(fmt));
        }
        assert_eq!(state.session().file_path(), Some(base_proj.as_path()));
    }

    call_ok_json(&mut state, "edit_undo", json!({}))?;
    assert_eq!((state.session().document().total_sheet_count(), state.session().file_path()), (3, Some(base_proj.as_path())));
    Ok(())
}

#[test]
fn export_emf_tsv_pdf_version_and_ttf_font_with_workdir_guard() -> TestResult {
    let dir = TempDir::new_canonical("cb_audit_export_parity")?;
    let outside = TempDir::new_canonical("cb_audit_export_outside")?;
    fs::write(dir.child("data.csv"), "X,Y\n1,10\n2,25\n3,40\n").map_err(|e| format!("write csv: {e}"))?;

    let fonts_dir = dir.child("fonts");
    fs::create_dir_all(&fonts_dir).map_err(|e| format!("mkdir fonts: {e}"))?;
    fs::write(fonts_dir.join("audit.ttf"), build_minimal_test_ttf("AuditEmbed-Regular")).map_err(|e| format!("write ttf: {e}"))?;
    fs::write(fonts_dir.join("corrupt.ttf"), b"OTTO_not_truetype_outlines").map_err(|e| format!("write bad ttf: {e}"))?;
    let outside_ttf = outside.child("escape.ttf");
    fs::write(&outside_ttf, build_minimal_test_ttf("Outside-Regular")).map_err(|e| format!("write outside ttf: {e}"))?;

    let mut state = McpServerState::with_workdir(&dir.path).map_err(|e| format!("with_workdir: {e}"))?;
    call_ok_json(&mut state, "open_file", json!({ "path": "data.csv", "sheet_id": "ds-1" }))?;
    run_command_steps(&mut state, &[("graph.create", json!({ "data_sheet_id": "ds-1", "sheet_id": "g-1", "kind": "xy", "title": "Audit Figure" }))])?;

    let emf_inline = call_ok_json(&mut state, "export", json!({ "format": "emf", "sheet_id": "g-1" }))?;
    assert_eq!((&emf_inline["format"], &emf_inline["encoding"]), (&json!("emf"), &json!("base64")));
    let emf_bytes = decode_base64(emf_inline["data"].as_str().ok_or("missing emf data")?)?;
    assert!(emf_bytes.len() > 44 && emf_bytes.get(0..4) == Some(&[1, 0, 0, 0]) && emf_bytes.get(40..44) == Some(b" EMF"));

    let emf_disk = call_ok_json(&mut state, "export", json!({ "format": "emf", "sheet_id": "g-1", "output_path": "out/fig.emf" }))?;
    assert_eq!((&emf_disk["exported"], &emf_disk["format"]), (&json!(true), &json!("emf")));
    assert_eq!(fs::read(dir.child("out/fig.emf")).map_err(|e| format!("read fig.emf: {e}"))?, emf_bytes);

    for (args, needle) in
        [(json!({ "format": "tsv", "sheet_id": "ds-1" }), '\t'), (json!({ "format": "tsv", "sheet_id": "ds-1", "csv_delimiter": ";" }), ';')]
    {
        let res = call_tool(&mut state, "export", args).map_err(|e| format!("tsv export: {e:?}"))?;
        assert!(!res.is_error);
        let Some(ContentBlock::Text { text }) = res.content.first() else {
            return Err(String::from("expected text block"));
        };
        assert!(text.contains(needle), "expected '{needle}' in {text:?}");
    }

    let pdf14 =
        call_ok_json(&mut state, "export", json!({ "format": "pdf", "sheet_id": "g-1", "pdf_version": "1.4", "ttf_font": "fonts/audit.ttf" }))?;
    let pdf14_bytes = decode_base64(pdf14["data"].as_str().ok_or("missing pdf data")?)?;
    let pdf14_latin1: String = pdf14_bytes.iter().map(|&b| char::from(b)).collect();
    assert!(pdf14_bytes.starts_with(b"%PDF-1.4\n"));
    assert!(
        pdf14_latin1.contains("/Subtype /Type0")
            && pdf14_latin1.contains("/Subtype /CIDFontType2")
            && pdf14_latin1.contains("/FontFile2")
            && pdf14_latin1.contains("/BaseFont /AuditEmbed-Regular")
    );

    let pdf17 = call_ok_json(&mut state, "export", json!({ "format": "pdf", "sheet_id": "g-1" }))?;
    assert!(decode_base64(pdf17["data"].as_str().ok_or("missing pdf17 data")?)?.starts_with(b"%PDF-1.7\n"));

    run_tool_cases(
        &mut state,
        &[
            ToolCallCase {
                label: "bad_font",
                tool: "export",
                args: json!({ "format": "pdf", "sheet_id": "g-1", "ttf_font": "fonts/corrupt.ttf" }),
                expect: ToolExpect::IsErrorCode("bad_input"),
                check: noop_check,
            },
            ToolCallCase {
                label: "esc_rel_ttf",
                tool: "export",
                args: json!({ "format": "pdf", "sheet_id": "g-1", "ttf_font": "../outside.ttf" }),
                expect: ToolExpect::IsErrorCode("path_escape"),
                check: noop_check,
            },
            ToolCallCase {
                label: "esc_abs_ttf",
                tool: "export",
                args: json!({ "format": "pdf", "sheet_id": "g-1", "ttf_font": outside_ttf.display().to_string() }),
                expect: ToolExpect::IsErrorCode("path_escape"),
                check: noop_check,
            },
        ],
    )
}

#[test]
fn live_attach_doc_inspect_enriches_summary_for_default_and_include_cells() -> TestResult {
    let seen_calls: RecordedCalls = Arc::new(Mutex::named("test.live_doc_inspect.seen", Vec::new()));
    let seen_clone = Arc::clone(&seen_calls);
    let mut state = McpServerState::with_control_port(49301)?.with_control_handler(move |method, params| {
        if let Ok(mut guard) = seen_clone.lock_or_recover() {
            guard.push((method.to_owned(), params.clone()));
        }
        match method {
            "ping" => Ok(json!({ "pong": true })),
            "state.snapshot" => Ok(json!({ "title": "Live Study", "active_sheet_id": "ds-1", "navigator_open": true, "zoom": 1.25 })),
            "doc.inspect" => match params.get("sheet_id").and_then(Value::as_str) {
                Some(sheet_id) => Ok(json!({ "section": "Data", "id": sheet_id, "title": "Live Data", "include_cells_echo": params.get("include_cells").cloned().unwrap_or(Value::Null) })),
                None => Ok(json!({
                    "title": "Live Study", "file_path": "/work/live_study.curvebook", "dirty": true,
                    "counts": { "total": 2, "data": 1, "info": 0, "results": 0, "graphs": 1, "layouts": 0 },
                    "data_sheets": [{ "id": "ds-1", "title": "Live Data", "kind": "xy", "rows": 3, "cols": 2, "frozen": false }],
                    "info_sheets": [], "result_sheets": [], "graph_sheets": [{ "id": "g-1", "title": "Live Graph", "initialized": true }], "layout_sheets": [],
                })),
            },
            other => Err(format!("unexpected method {other}")),
        }
    });

    run_tool_cases(
        &mut state,
        &[
            ToolCallCase {
                label: "default_inspect",
                tool: "doc_inspect",
                args: json!({}),
                expect: ToolExpect::Ok,
                check: |r| {
                    assert_eq!(
                        (&r["mode"], &r["control_port"], &r["snapshot"]["zoom"], &r["title"], &r["file_path"], &r["dirty"], &r["total_sheet_count"]),
                        (
                            &json!("live_attach"),
                            &json!(49301),
                            &json!(1.25),
                            &json!("Live Study"),
                            &json!("/work/live_study.curvebook"),
                            &json!(true),
                            &json!(2)
                        )
                    );
                    assert_eq!((&r["sheets"]["data"][0]["id"], &r["graphs"][0]["id"]), (&json!("ds-1"), &json!("g-1")));
                    assert!(r["sheets"]["info"].is_array() && r["analyses"].is_array() && r["layouts"].is_array());
                    Ok(())
                },
            },
            ToolCallCase {
                label: "include_cells_root",
                tool: "doc_inspect",
                args: json!({ "include_cells": true }),
                expect: ToolExpect::Ok,
                check: |r| {
                    assert_eq!(
                        (&r["mode"], &r["snapshot"]["navigator_open"], &r["total_sheet_count"], &r["sheets"]["data"][0]["id"]),
                        (&json!("live_attach"), &json!(true), &json!(2), &json!("ds-1"))
                    );
                    Ok(())
                },
            },
            ToolCallCase {
                label: "include_cells_single",
                tool: "doc_inspect",
                args: json!({ "sheet_id": "ds-1", "include_cells": true }),
                expect: ToolExpect::Ok,
                check: |r| {
                    assert_eq!(
                        (&r["mode"], &r["section"], &r["id"], &r["include_cells_echo"]),
                        (&json!("live_attach"), &json!("data"), &json!("ds-1"), &json!(true))
                    );
                    Ok(())
                },
            },
        ],
    )?;

    let calls = seen_calls.lock_or_recover().map_err(|e| format!("lock: {e}"))?;
    let method_names: Vec<&str> = calls.iter().map(|(m, _)| m.as_str()).collect();
    assert_eq!(method_names, vec!["state.snapshot", "doc.inspect", "state.snapshot", "doc.inspect", "doc.inspect"]);
    Ok(())
}

#[test]
fn live_attach_command_batch_delegates_to_desktop_command_batch_with_full_rollback() -> TestResult {
    struct MockDesktop {
        session: Session,
        rulers_visible: bool,
        methods: Vec<String>,
    }
    let desktop =
        Arc::new(Mutex::named("test.live_batch.desktop", MockDesktop { session: Session::new(), rulers_visible: false, methods: Vec::new() }));
    {
        let mut guard = desktop.lock_or_recover().map_err(|e| format!("lock: {e}"))?;
        let cancel = std::sync::atomic::AtomicBool::new(false);
        guard
            .session
            .execute_with_caller("sheet.createData", json!({ "sheet_id": "seed", "title": "Seed", "cols": 2, "rows": 3 }), Caller::Control, &cancel)
            .map_err(|e| format!("seed: {e}"))?;
        guard
            .session
            .execute_with_caller("table.setCell", json!({ "sheet_id": "seed", "row": 0, "col": 0, "value": 7.0 }), Caller::Control, &cancel)
            .map_err(|e| format!("seed cell: {e}"))?;
    }

    let desktop_cb = Arc::clone(&desktop);
    let mut state = McpServerState::with_control_port(49302)?.with_control_handler(move |method, params| {
        let mut guard = desktop_cb.lock_or_recover().map_err(|e| format!("lock: {e}"))?;
        guard.methods.push(method.to_owned());
        match method {
            "ping" => Ok(json!({ "pong": true })),
            "command.batch" => {
                let atomic = params.get("atomic").and_then(Value::as_bool).unwrap_or(false);
                let commands = params.get("commands").and_then(Value::as_array).cloned().unwrap_or_default();
                let baseline_session = atomic.then(|| guard.session.clone());
                let baseline_rulers = guard.rulers_visible;
                let cancel = std::sync::atomic::AtomicBool::new(false);
                let mut results = Vec::new();
                for (idx, step) in commands.iter().enumerate() {
                    let cmd_id = step.get("command_id").and_then(Value::as_str).unwrap_or("");
                    let step_params = step.get("params").cloned().unwrap_or_else(|| json!({}));
                    let step_res: Result<Value, String> = if cmd_id == "ui.rulers.toggle" {
                        guard.rulers_visible = step_params.get("visible").and_then(Value::as_bool).unwrap_or(!guard.rulers_visible);
                        Ok(json!({ "rulers_visible": guard.rulers_visible }))
                    } else if cmd_id == "export.svg" {
                        Ok(json!({ "command_id": cmd_id, "mutated": false, "payload": { "path": step_params.get("path") } }))
                    } else {
                        guard
                            .session
                            .execute_with_caller(cmd_id, step_params, Caller::Control, &cancel)
                            .and_then(|out| {
                                serde_json::to_value(out)
                                    .map_err(|e| curvebook_engine::EngineError::with_code(curvebook_doc::ErrorCode::InternalError, e.to_string()))
                            })
                            .map_err(|e| e.to_string())
                    };
                    match step_res {
                        Ok(val) => results.push(json!({ "index": idx, "command": cmd_id, "result": val })),
                        Err(msg) => {
                            if let Some(prev) = baseline_session {
                                guard.session = prev;
                                guard.rulers_visible = baseline_rulers;
                            }
                            return Err(format!("batch step {idx} ({cmd_id}) failed (rolled_back={atomic}): {msg}"));
                        }
                    }
                }
                Ok(json!({ "atomic": atomic, "count": results.len(), "results": results }))
            }
            other => Err(format!("unexpected live method {other}")),
        }
    });

    let ok_batch = call_ok_json(
        &mut state,
        "command_batch",
        json!({
            "atomic": true,
            "commands": [{ "command_id": "sheet.createData", "params": { "sheet_id": "added", "title": "Added", "cols": 2, "rows": 2 } }, { "command_id": "ui.rulers.toggle", "params": { "visible": true } }]
        }),
    )?;
    assert_eq!(
        (
            &ok_batch["atomic"],
            &ok_batch["count"],
            &ok_batch["results"][0]["ok"],
            &ok_batch["results"][1]["ok"],
            &ok_batch["results"][1]["outcome"]["live_attach"],
            &ok_batch["results"][1]["outcome"]["result"]["rulers_visible"]
        ),
        (&json!(true), &json!(2), &json!(true), &json!(true), &json!(true), &json!(true))
    );

    let (pre_fail_count, pre_fail_undo) = {
        let g = desktop.lock_or_recover().map_err(|e| format!("lock: {e}"))?;
        (g.session.document().total_sheet_count(), g.session.undo_depth())
    };
    assert_eq!(pre_fail_count, 2);

    let fail_batch = call_err_json(
        &mut state,
        "command_batch",
        json!({
            "atomic": true,
            "commands": [{ "command_id": "edit.undo", "params": {} }, { "command_id": "file.new", "params": { "title": "Wiped" } }, { "command_id": "ui.rulers.toggle", "params": { "visible": false } }, { "command_id": "nonexistent.command", "params": {} }]
        }),
    )?;
    assert_eq!(
        (
            &fail_batch["atomic"],
            &fail_batch["failed_index"],
            &fail_batch["failed_command_id"],
            &fail_batch["rolled_back"],
            &fail_batch["session_rolled_back"],
            &fail_batch["filesystem_side_effects_persisted"]
        ),
        (&json!(true), &json!(3), &json!("nonexistent.command"), &json!(true), &json!(true), &json!(false))
    );

    {
        let g = desktop.lock_or_recover().map_err(|e| format!("lock: {e}"))?;
        assert_eq!((g.session.document().total_sheet_count(), g.session.undo_depth(), g.rulers_visible), (pre_fail_count, pre_fail_undo, true));
    }

    let fs_fail = call_err_json(
        &mut state,
        "command_batch",
        json!({
            "atomic": true,
            "commands": [{ "command_id": "export.svg", "params": { "sheet_id": "g-1", "path": "/work/already_written.svg" } }, { "command_id": "nonexistent.after.export", "params": {} }]
        }),
    )?;
    assert_eq!(
        (
            &fs_fail["atomic"],
            &fs_fail["failed_index"],
            &fs_fail["failed_command_id"],
            &fs_fail["session_rolled_back"],
            &fs_fail["filesystem_side_effects_persisted"],
            &fs_fail["rolled_back"],
            &fs_fail["persisted_filesystem_steps"][0]["command_id"]
        ),
        (&json!(true), &json!(1), &json!("nonexistent.after.export"), &json!(true), &json!(true), &json!(false), &json!("export.svg"))
    );

    assert_eq!(desktop.lock_or_recover().map_err(|e| format!("lock: {e}"))?.methods, vec!["command.batch", "command.batch", "command.batch"]);
    Ok(())
}

#[test]
fn live_attach_export_writes_directly_without_base64_and_inline_decodes_base64() -> TestResult {
    let dir = TempDir::new_canonical("cb_audit_live_export")?;
    let (out_pdf, ttf_path) = (dir.child("direct_desktop.pdf"), dir.child("custom.ttf"));
    fs::write(&ttf_path, build_minimal_test_ttf("LiveEmbed-Regular")).map_err(|e| format!("write ttf: {e}"))?;

    let captured_params: Arc<Mutex<Vec<Value>>> = Arc::new(Mutex::named("test.live_export.captured", Vec::new()));
    let captured_clone = Arc::clone(&captured_params);
    let mut state = McpServerState::with_control_port(49303)?.with_control_handler(move |method, params| match method {
        "ping" => Ok(json!({ "pong": true })),
        "doc.export" => {
            if let Ok(mut guard) = captured_clone.lock_or_recover() {
                guard.push(params.clone());
            }
            if let Some(dest) = params.get("path").and_then(Value::as_str) {
                let bytes = b"%PDF-1.4\n%direct-desktop-write\n";
                fs::write(dest, bytes).map_err(|e| format!("write dest: {e}"))?;
                Ok(json!({ "exported": true, "format": params.get("format").cloned().unwrap_or(json!("pdf")), "sheet_id": "g-live", "path": dest, "bytes_written": bytes.len() }))
            } else {
                let fmt = params.get("format").and_then(Value::as_str).unwrap_or("tsv");
                let raw: &[u8] = if fmt == "emf" { b"\x01\x00\x00\x00fake-emf" } else { b"X\tY\n1\t2\n" };
                Ok(json!({ "format": fmt, "sheet_id": "ds-live", "bytes_len": raw.len(), "encoding": "base64", "data_base64": encode_base64(raw) }))
            }
        }
        other => Err(format!("unexpected method {other}")),
    });

    let direct_res = call_ok_json(
        &mut state,
        "export",
        json!({ "format": "pdf", "sheet_id": "g-live", "pdf_version": "1.4", "ttf_font": ttf_path.display().to_string(), "output_path": out_pdf.display().to_string() }),
    )?;
    assert_eq!(
        (
            &direct_res["exported"],
            &direct_res["mode"],
            &direct_res["control_port"],
            &direct_res["format"],
            &direct_res["sheet_id"],
            &direct_res["path"],
            &direct_res["bytes_written"]
        ),
        (
            &json!(true),
            &json!("live_attach"),
            &json!(49303),
            &json!("pdf"),
            &json!("g-live"),
            &json!(out_pdf.display().to_string()),
            &json!(b"%PDF-1.4\n%direct-desktop-write\n".len())
        )
    );
    assert!(out_pdf.is_file());

    let inline_emf = call_ok_json(&mut state, "export", json!({ "format": "emf", "sheet_id": "g-live" }))?;
    assert_eq!((&inline_emf["format"], &inline_emf["encoding"]), (&json!("emf"), &json!("base64")));

    let inline_tsv = call_tool(&mut state, "export", json!({ "format": "tsv", "sheet_id": "ds-live" })).map_err(|e| format!("inline tsv: {e:?}"))?;
    assert!(!inline_tsv.is_error);
    let Some(ContentBlock::Text { text }) = inline_tsv.content.first() else {
        return Err(String::from("expected text block"));
    };
    assert_eq!(text, "X\tY\n1\t2\n");

    let calls = captured_params.lock_or_recover().map_err(|e| format!("lock: {e}"))?;
    assert_eq!(
        (calls.len(), &calls[0]["path"], &calls[0]["pdf_version"], &calls[0]["ttf_font"]),
        (3, &json!(out_pdf.display().to_string()), &json!("1.4"), &json!(ttf_path.display().to_string()))
    );
    assert!(calls[1].get("path").is_none() && calls[2].get("path").is_none());
    Ok(())
}

#[test]
fn da_06_02_live_attach_absolutizes_relative_paths_against_mcp_cwd() -> TestResult {
    let cwd = std::env::current_dir().map_err(|e| format!("current_dir: {e}"))?;
    let (expected_save, expected_export, expected_font, expected_shot) = (
        cwd.join("relative_dir/out_project.curvebook"),
        cwd.join("relative_dir/out_figure.pdf"),
        cwd.join("relative_dir/custom_font.ttf"),
        cwd.join("relative_dir/screen.png"),
    );

    let captured: RecordedCalls = Arc::new(Mutex::named("test.da_06_02.captured", Vec::new()));
    let captured_clone = Arc::clone(&captured);
    let mut state = McpServerState::with_control_port(49304)?.with_control_handler(move |method, params| {
        if let Ok(mut guard) = captured_clone.lock_or_recover() {
            guard.push((method.to_owned(), params.clone()));
        }
        match method {
            "ping" => Ok(json!({ "pong": true })),
            "engine.execute" => Ok(json!({ "mutated": false, "payload": {} })),
            "doc.inspect" => Ok(json!({ "schema_version": 2, "counts": { "total": 1 } })),
            "doc.export" => Ok(json!({ "exported": true, "format": "pdf", "sheet_id": "g-1", "path": params.get("path").cloned().unwrap_or(Value::Null), "bytes_written": 16 })),
            "ui.screenshot" => Ok(json!({ "format": "png", "path": params.get("path").cloned().unwrap_or(Value::Null), "data_base64": encode_base64(b"\x89PNG\r\n\x1a\n") })),
            other => Err(format!("unexpected method {other}")),
        }
    });

    assert_eq!(
        call_ok_json(&mut state, "save_file", json!({ "path": "relative_dir/out_project.curvebook" }))?["path"].as_str(),
        Some(expected_save.to_string_lossy().as_ref())
    );
    assert_eq!(
        call_ok_json(
            &mut state,
            "export",
            json!({ "format": "pdf", "sheet_id": "g-1", "output_path": "relative_dir/out_figure.pdf", "ttf_font": "relative_dir/custom_font.ttf" })
        )?["path"]
            .as_str(),
        Some(expected_export.to_string_lossy().as_ref())
    );
    call_ok_json(&mut state, "enable_toolset", json!({ "group": "gui" }))?;
    assert_eq!(
        call_ok_json(&mut state, "ui_screenshot", json!({ "path": "relative_dir/screen.png" }))?["path"].as_str(),
        Some(expected_shot.to_string_lossy().as_ref())
    );

    let calls = captured.lock_or_recover().map_err(|e| format!("lock: {e}"))?;
    assert_eq!(
        calls.iter().find(|(m, _)| m == "engine.execute").ok_or("missing engine.execute")?.1.pointer("/params/path").and_then(Value::as_str),
        Some(expected_save.to_string_lossy().as_ref())
    );
    let doc_export = calls.iter().find(|(m, _)| m == "doc.export").ok_or("missing doc.export")?;
    assert_eq!(
        (doc_export.1.get("path").and_then(Value::as_str), doc_export.1.get("ttf_font").and_then(Value::as_str)),
        (Some(expected_export.to_string_lossy().as_ref()), Some(expected_font.to_string_lossy().as_ref()))
    );
    assert_eq!(
        calls.iter().find(|(m, _)| m == "ui.screenshot").ok_or("missing ui.screenshot")?.1.get("path").and_then(Value::as_str),
        Some(expected_shot.to_string_lossy().as_ref())
    );
    Ok(())
}

#[test]
fn de_14_live_attach_curvebook_open_skips_redundant_parse_and_forwards_warnings() -> TestResult {
    let tmp = TempDir::new("de14-live")?;
    let (cb_path, cbt_path) = (tmp.child("unreadable_fake.curvebook"), tmp.child("unreadable_fake.cbtemplate"));
    fs::write(&cb_path, b"NOT_A_VALID_ZIP_SO_LOCAL_PARSE_WOULD_FAIL").map_err(|e| e.to_string())?;
    fs::write(&cbt_path, b"NOT_A_VALID_ZIP_EITHER").map_err(|e| e.to_string())?;

    let mut state = McpServerState::with_control_port(49305)?.with_control_handler(|method, params| match method {
        "ping" => Ok(json!({ "pong": true })),
        "engine.execute" => {
            let cmd = params.get("command_id").and_then(Value::as_str).unwrap_or("");
            Ok(json!({ "mutated": true, "payload": { "title": format!("Live {cmd}"), "sheet_count": 3, "added_sheets": 3, "merged_sheet_ids": ["d1"], "source_label": "f" }, "warnings": [format!("warning from {cmd}")] }))
        }
        other => Err(format!("unexpected method {other}")),
    });

    assert_eq!(
        call_ok_json(&mut state, "open_file", json!({ "path": cb_path.display().to_string() }))?["warnings"],
        json!(["warning from project.open"])
    );
    assert_eq!(
        call_ok_json(&mut state, "open_file", json!({ "path": cbt_path.display().to_string() }))?["warnings"],
        json!(["warning from project.instantiateTemplate"])
    );
    Ok(())
}

fn json_type_tag(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "bool",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

fn assert_schema_parity(label: &str, headless: &Value, live: &Value, ignore_live_only: &[&str]) -> Result<(), String> {
    let h_obj = headless.as_object().ok_or_else(|| format!("{label}: headless not object"))?;
    let l_obj = live.as_object().ok_or_else(|| format!("{label}: live not object"))?;
    let h_keys: std::collections::BTreeSet<&str> = h_obj.keys().map(String::as_str).collect();
    let l_keys: std::collections::BTreeSet<&str> = l_obj.keys().map(String::as_str).filter(|k| !ignore_live_only.contains(k)).collect();
    if h_keys != l_keys {
        return Err(format!("{label}: key set mismatch\nheadless={h_keys:?}\nlive={l_keys:?}"));
    }
    for k in &h_keys {
        let hv = &h_obj[*k];
        let lv = &l_obj[*k];
        if json_type_tag(hv) != json_type_tag(lv) {
            return Err(format!("{label}: key `{k}` type mismatch: headless={}, live={}", json_type_tag(hv), json_type_tag(lv)));
        }
        if let (Some(ha), Some(la)) = (hv.as_array(), lv.as_array())
            && !ha.is_empty()
            && !la.is_empty()
            && ha[0].is_object()
            && la[0].is_object()
        {
            assert_schema_parity(&format!("{label}.{k}[0]"), &ha[0], &la[0], &[])?;
        }
        if hv.is_object() && lv.is_object() && *k != "spec" {
            assert_schema_parity(&format!("{label}.{k}"), hv, lv, &[])?;
        }
    }
    Ok(())
}

#[test]
fn headless_and_live_attach_share_result_sheet_and_overview_schema() -> TestResult {
    use curvebook_doc::SheetId;
    use curvebook_engine::services::{
        ExportArtifactFormat, ExportArtifactRequest, ExportTarget, export_document_artifact, inspect_document_control_json,
    };

    let mut headless = McpServerState::new();
    run_command_steps(
        &mut headless,
        &[
            ("sheet.createData", json!({ "sheet_id": "ds-1", "title": "Groups", "kind": "Column", "rows": 4, "cols": 2 })),
            (
                "table.setCells",
                json!({
                    "sheet_id": "ds-1",
                    "edits": [
                        { "row": 0, "col": 0, "value": 10.0 }, { "row": 1, "col": 0, "value": 12.0 }, { "row": 2, "col": 0, "value": 14.0 },
                        { "row": 0, "col": 1, "value": 20.0 }, { "row": 1, "col": 1, "value": 24.0 }, { "row": 2, "col": 1, "value": 28.0 }
                    ]
                }),
            ),
            ("stats.run", json!({ "sheet_id": "res-1", "source_sheet_id": "ds-1", "kind": "descriptive" })),
            ("graph.create", json!({ "sheet_id": "g-1", "data_sheet_id": "ds-1", "title": "Plot" })),
        ],
    )?;

    let live_session = Arc::new(Mutex::named("test.parity.session", headless.session().clone()));
    let live_cb = Arc::clone(&live_session);
    let mut live = McpServerState::with_control_port(49399)?.with_control_handler(move |method, params| {
        let guard = live_cb.lock_or_recover().map_err(|e| format!("lock: {e}"))?;
        let doc = guard.document();
        match method {
            "ping" => Ok(json!({ "pong": true })),
            "state.snapshot" => Ok(json!({
                "title": doc.title,
                "active_sheet_id": doc.active_sheet_id.as_ref().map(SheetId::as_str),
            })),
            "doc.inspect" => {
                let include_cells = params.get("include_cells").and_then(Value::as_bool).unwrap_or(false);
                let sid = params.get("sheet_id").and_then(Value::as_str).map(SheetId::new);
                let mut val = inspect_document_control_json(doc, guard.is_dirty(), guard.file_path(), sid.as_ref(), include_cells)
                    .map_err(|e| e.to_string())?;
                if let Some(obj) = val.as_object_mut() {
                    if let Some(ref s) = sid {
                        if let Some(ds) = doc.data_sheet(s)
                            && (include_cells || !ds.linked_regions.is_empty())
                        {
                            obj.insert(String::from("linked_regions_entries"), json!(ds.linked_regions));
                        } else if let Some(gs) = doc.graph_sheet(s) {
                            obj.insert(String::from("spec_kind"), json!(gs.spec.kind));
                            if !gs.spec.primary_source_sheet_id.as_str().is_empty() {
                                obj.insert(String::from("primary_source_sheet_id"), json!(gs.spec.primary_source_sheet_id));
                            }
                            obj.insert(String::from("series_count"), json!(gs.spec.series.len()));
                            obj.insert(String::from("annotations_count"), json!(gs.spec.annotations.len()));
                            obj.insert(String::from("comparisons_count"), json!(gs.spec.comparisons.len()));
                            let series_brief: Vec<Value> = gs
                                .spec
                                .series
                                .iter()
                                .map(|sr| json!({ "legend_label": sr.legend_label, "source_sheet_id": sr.source_sheet_id, "data_set_index": sr.data_set_index }))
                                .collect();
                            obj.insert(String::from("series_summary"), Value::Array(series_brief));
                        } else if let Some(ls) = doc.layout_sheet(s) {
                            obj.insert(String::from("width"), json!(ls.spec.width));
                            obj.insert(String::from("height"), json!(ls.spec.height));
                            obj.insert(String::from("unit"), json!(ls.spec.unit));
                            obj.insert(String::from("orientation"), json!(ls.spec.orientation));
                            obj.insert(String::from("items_count"), json!(ls.spec.items.len()));
                        }
                    } else {
                        if let Some(Value::Array(data_arr)) = obj.get_mut("data_sheets") {
                            for (entry, ds) in data_arr.iter_mut().zip(doc.data_sheets.iter()) {
                                if let Some(m) = entry.as_object_mut() {
                                    m.insert(String::from("info_sheet_id"), json!(ds.info_sheet_id));
                                    m.insert(String::from("linked_regions_count"), json!(ds.linked_regions.len()));
                                    m.insert(String::from("upstream_dependencies"), json!(doc.upstream_dependencies(&ds.id)));
                                }
                            }
                        }
                        if let Some(Value::Array(res_arr)) = obj.get_mut("result_sheets") {
                            for (entry, rs) in res_arr.iter_mut().zip(doc.result_sheets.iter()) {
                                if let Some(m) = entry.as_object_mut() {
                                    m.insert(String::from("source_sheet_id"), json!(rs.analysis.source_sheet_id));
                                    if !rs.analysis.selected_data_sets.is_empty() {
                                        m.insert(String::from("selected_data_sets"), json!(rs.analysis.selected_data_sets));
                                    }
                                    m.insert(String::from("has_analyzable_data"), json!(rs.analyzable_data.is_some()));
                                    m.insert(String::from("pairwise_comparisons_count"), json!(rs.pairwise_comparisons.len()));
                                    m.insert(String::from("fitted_curves_count"), json!(rs.fitted_curves.len()));
                                    if !rs.cell_details.is_empty() {
                                        m.insert(String::from("cell_details"), json!(rs.cell_details));
                                    }
                                    if matches!(
                                        &rs.analysis.kind,
                                        curvebook_doc::AnalysisKind::NonlinearRegression(nl) if nl.method == curvebook_doc::FitMethod::RobustCauchy
                                    ) {
                                        m.insert(String::from("inference_availability"), Value::String(String::from("NotApplicableInRobustMode")));
                                    }
                                    m.insert(String::from("upstream_dependencies"), json!(doc.upstream_dependencies(&rs.id)));
                                }
                            }
                        }
                        if let Some(Value::Array(graph_arr)) = obj.get_mut("graph_sheets") {
                            for (entry, gs) in graph_arr.iter_mut().zip(doc.graph_sheets.iter()) {
                                if let Some(m) = entry.as_object_mut() {
                                    m.insert(String::from("spec_kind"), json!(gs.spec.kind));
                                    m.insert(String::from("primary_source_sheet_id"), json!(gs.spec.primary_source_sheet_id));
                                    m.insert(String::from("series_count"), json!(gs.spec.series.len()));
                                    m.insert(String::from("annotations_count"), json!(gs.spec.annotations.len()));
                                    m.insert(String::from("comparisons_count"), json!(gs.spec.comparisons.len()));
                                    m.insert(String::from("canvas_size_pt"), json!(gs.spec.canvas_size_pt));
                                    m.insert(String::from("frame_preset"), json!(gs.spec.frame_preset));
                                    m.insert(String::from("upstream_dependencies"), json!(doc.upstream_dependencies(&gs.id)));
                                }
                            }
                        }
                        if let Some(Value::Array(layout_arr)) = obj.get_mut("layout_sheets") {
                            for (entry, ls) in layout_arr.iter_mut().zip(doc.layout_sheets.iter()) {
                                if let Some(m) = entry.as_object_mut() {
                                    m.insert(String::from("width"), json!(ls.spec.width));
                                    m.insert(String::from("height"), json!(ls.spec.height));
                                    m.insert(String::from("unit"), json!(ls.spec.unit));
                                    m.insert(String::from("orientation"), json!(ls.spec.orientation));
                                    m.insert(String::from("page_size_pt"), json!(ls.spec.page_size_pt()));
                                    m.insert(String::from("items_count"), json!(ls.spec.items.len()));
                                    m.insert(String::from("upstream_dependencies"), json!(doc.upstream_dependencies(&ls.id)));
                                }
                            }
                        }
                        obj.insert(String::from("hooks"), json!([]));
                    }
                }
                Ok(val)
            }
            "doc.export" => {
                let sid = params.get("sheet_id").and_then(Value::as_str).map(SheetId::new);
                let art = export_document_artifact(
                    doc,
                    &ExportArtifactRequest {
                        target: ExportTarget::AutoOrExplicit(sid),
                        format: ExportArtifactFormat::Json { pretty: false },
                        strict: false,
                    },
                    None,
                    "parity",
                )
                .map_err(|e| e.to_string())?;
                Ok(json!({ "data_base64": encode_base64(&art.bytes) }))
            }
            other => Err(format!("unexpected method {other}")),
        }
    });

    for (label, args) in [
        ("overview_all", json!({})),
        ("overview_analyses", json!({ "sections": ["analyses"] })),
        ("data_default", json!({ "sheet_id": "ds-1" })),
        ("data_cells", json!({ "sheet_id": "ds-1", "include_cells": true })),
        ("result_default", json!({ "sheet_id": "res-1" })),
        ("result_cells", json!({ "sheet_id": "res-1", "include_cells": true })),
        ("graph_default", json!({ "sheet_id": "g-1" })),
        ("graph_cells", json!({ "sheet_id": "g-1", "include_cells": true })),
    ] {
        let h = call_ok_json(&mut headless, "doc_inspect", args.clone())?;
        let l = call_ok_json(&mut live, "doc_inspect", args)?;
        assert_schema_parity(label, &h, &l, &["mode", "control_port", "snapshot"])?;
    }

    for uri in ["sheet://ds-1", "sheet://res-1", "sheet://g-1"] {
        let h_resp = rpc_roundtrip(&mut headless, 10, "resources/read", json!({ "uri": uri }))?;
        let l_resp = rpc_roundtrip(&mut live, 11, "resources/read", json!({ "uri": uri }))?;
        let h_val: Value =
            serde_json::from_str(h_resp["result"]["contents"][0]["text"].as_str().ok_or("headless text")?).map_err(|e| e.to_string())?;
        let l_val: Value = serde_json::from_str(l_resp["result"]["contents"][0]["text"].as_str().ok_or("live text")?).map_err(|e| e.to_string())?;
        assert_schema_parity(uri, &h_val, &l_val, &[])?;
    }
    Ok(())
}

/// Runs one canonical end-to-end MCP workflow script (mutations via `command_run` and
/// `command_batch`, inspection via `doc_inspect` and `resources/read`, inline exports,
/// `save_file`/`open_file`, and error/rollback paths) across both the headless transport and a
/// live-attach control transport backed by a real `Session`, asserting recursive response-schema
/// parity at every step (`CB-091`).
#[test]
fn canonical_script_headless_vs_live_attach_schema_parity() -> TestResult {
    use curvebook_engine::services::{
        ExportArtifactFormat, ExportArtifactRequest, ExportTarget, export_document_artifact, inspect_document_control_json,
    };

    let tmp = TempDir::new("cb091-parity")?;
    let headless_save = tmp.child("headless.curvebook");
    let live_save = tmp.child("live.curvebook");

    let mut headless = McpServerState::new();
    let live_session = Arc::new(Mutex::named("test.cb091.live_session", Session::new()));
    let live_cb = Arc::clone(&live_session);

    let mut live = McpServerState::with_control_port(49401)?.with_control_handler(move |method, params| {
        let mut guard = live_cb.lock_or_recover().map_err(|e| format!("lock: {e}"))?;
        let cancel = std::sync::atomic::AtomicBool::new(false);
        match method {
            "ping" => Ok(json!({ "pong": true })),
            "state.snapshot" => Ok(json!({
                "title": guard.document().title,
                "active_sheet_id": guard.document().active_sheet_id.as_ref().map(SheetId::as_str),
            })),
            "engine.execute" => {
                let cmd_id = params.get("command_id").and_then(Value::as_str).unwrap_or("");
                let cmd_params = params.get("params").cloned().unwrap_or_else(|| json!({}));
                let out = guard
                    .execute_with_caller(cmd_id, cmd_params, Caller::Control, &cancel)
                    .map_err(|e| e.to_string())?;
                let mut val = serde_json::to_value(out).map_err(|e| e.to_string())?;
                if let Some(obj) = val.as_object_mut() {
                    obj.insert(String::from("dirty"), json!(guard.is_dirty()));
                }
                Ok(val)
            }
            "command.batch" => {
                let atomic = params.get("atomic").and_then(Value::as_bool).unwrap_or(false);
                let commands = params.get("commands").and_then(Value::as_array).cloned().unwrap_or_default();
                let baseline = atomic.then(|| guard.clone());
                let mut results = Vec::new();
                for (idx, step) in commands.iter().enumerate() {
                    let cmd_id = step.get("command_id").and_then(Value::as_str).unwrap_or("");
                    let step_params = step.get("params").cloned().unwrap_or_else(|| json!({}));
                    match guard.execute_with_caller(cmd_id, step_params, Caller::Control, &cancel) {
                        Ok(out) => {
                            let mut val = serde_json::to_value(out).map_err(|e| e.to_string())?;
                            if let Some(obj) = val.as_object_mut() {
                                obj.insert(String::from("dirty"), json!(guard.is_dirty()));
                            }
                            results.push(json!({ "index": idx, "command": cmd_id, "result": val }));
                        }
                        Err(err) => {
                            if let Some(prev) = baseline {
                                *guard = prev;
                            }
                            return Err(format!("batch step {idx} ({cmd_id}) failed (rolled_back={atomic}): {err}"));
                        }
                    }
                }
                Ok(json!({ "atomic": atomic, "count": results.len(), "results": results }))
            }
            "doc.inspect" => {
                let doc = guard.document();
                let include_cells = params.get("include_cells").and_then(Value::as_bool).unwrap_or(false);
                let sid = params.get("sheet_id").and_then(Value::as_str).map(SheetId::new);
                let mut val = inspect_document_control_json(doc, guard.is_dirty(), guard.file_path(), sid.as_ref(), include_cells)
                    .map_err(|e| e.to_string())?;
                if let Some(obj) = val.as_object_mut() {
                    if let Some(ref s) = sid {
                        if let Some(gs) = doc.graph_sheet(s) {
                            obj.insert(String::from("spec_kind"), json!(gs.spec.kind));
                            if !gs.spec.primary_source_sheet_id.as_str().is_empty() {
                                obj.insert(String::from("primary_source_sheet_id"), json!(gs.spec.primary_source_sheet_id));
                            }
                            obj.insert(String::from("series_count"), json!(gs.spec.series.len()));
                            obj.insert(String::from("annotations_count"), json!(gs.spec.annotations.len()));
                            obj.insert(String::from("comparisons_count"), json!(gs.spec.comparisons.len()));
                            let series_brief: Vec<Value> = gs
                                .spec
                                .series
                                .iter()
                                .map(|sr| json!({ "legend_label": sr.legend_label, "source_sheet_id": sr.source_sheet_id, "data_set_index": sr.data_set_index }))
                                .collect();
                            obj.insert(String::from("series_summary"), Value::Array(series_brief));
                        } else if let Some(ls) = doc.layout_sheet(s) {
                            obj.insert(String::from("width"), json!(ls.spec.width));
                            obj.insert(String::from("height"), json!(ls.spec.height));
                            obj.insert(String::from("unit"), json!(ls.spec.unit));
                            obj.insert(String::from("orientation"), json!(ls.spec.orientation));
                            obj.insert(String::from("items_count"), json!(ls.spec.items.len()));
                        }
                    } else {
                        if let Some(Value::Array(data_arr)) = obj.get_mut("data_sheets") {
                            for (entry, ds) in data_arr.iter_mut().zip(doc.data_sheets.iter()) {
                                if let Some(m) = entry.as_object_mut() {
                                    m.insert(String::from("info_sheet_id"), json!(ds.info_sheet_id));
                                    m.insert(String::from("linked_regions_count"), json!(ds.linked_regions.len()));
                                    m.insert(String::from("upstream_dependencies"), json!(doc.upstream_dependencies(&ds.id)));
                                }
                            }
                        }
                        if let Some(Value::Array(res_arr)) = obj.get_mut("result_sheets") {
                            for (entry, rs) in res_arr.iter_mut().zip(doc.result_sheets.iter()) {
                                if let Some(m) = entry.as_object_mut() {
                                    m.insert(String::from("source_sheet_id"), json!(rs.analysis.source_sheet_id));
                                    if !rs.analysis.selected_data_sets.is_empty() {
                                        m.insert(String::from("selected_data_sets"), json!(rs.analysis.selected_data_sets));
                                    }
                                    m.insert(String::from("has_analyzable_data"), json!(rs.analyzable_data.is_some()));
                                    m.insert(String::from("pairwise_comparisons_count"), json!(rs.pairwise_comparisons.len()));
                                    m.insert(String::from("fitted_curves_count"), json!(rs.fitted_curves.len()));
                                    if !rs.cell_details.is_empty() {
                                        m.insert(String::from("cell_details"), json!(rs.cell_details));
                                    }
                                    if matches!(
                                        &rs.analysis.kind,
                                        curvebook_doc::AnalysisKind::NonlinearRegression(nl) if nl.method == curvebook_doc::FitMethod::RobustCauchy
                                    ) {
                                        m.insert(String::from("inference_availability"), Value::String(String::from("NotApplicableInRobustMode")));
                                    }
                                    m.insert(String::from("upstream_dependencies"), json!(doc.upstream_dependencies(&rs.id)));
                                }
                            }
                        }
                        if let Some(Value::Array(graph_arr)) = obj.get_mut("graph_sheets") {
                            for (entry, gs) in graph_arr.iter_mut().zip(doc.graph_sheets.iter()) {
                                if let Some(m) = entry.as_object_mut() {
                                    m.insert(String::from("spec_kind"), json!(gs.spec.kind));
                                    m.insert(String::from("primary_source_sheet_id"), json!(gs.spec.primary_source_sheet_id));
                                    m.insert(String::from("series_count"), json!(gs.spec.series.len()));
                                    m.insert(String::from("annotations_count"), json!(gs.spec.annotations.len()));
                                    m.insert(String::from("comparisons_count"), json!(gs.spec.comparisons.len()));
                                    m.insert(String::from("canvas_size_pt"), json!(gs.spec.canvas_size_pt));
                                    m.insert(String::from("frame_preset"), json!(gs.spec.frame_preset));
                                    m.insert(String::from("upstream_dependencies"), json!(doc.upstream_dependencies(&gs.id)));
                                }
                            }
                        }
                        if let Some(Value::Array(layout_arr)) = obj.get_mut("layout_sheets") {
                            for (entry, ls) in layout_arr.iter_mut().zip(doc.layout_sheets.iter()) {
                                if let Some(m) = entry.as_object_mut() {
                                    m.insert(String::from("width"), json!(ls.spec.width));
                                    m.insert(String::from("height"), json!(ls.spec.height));
                                    m.insert(String::from("unit"), json!(ls.spec.unit));
                                    m.insert(String::from("orientation"), json!(ls.spec.orientation));
                                    m.insert(String::from("page_size_pt"), json!(ls.spec.page_size_pt()));
                                    m.insert(String::from("items_count"), json!(ls.spec.items.len()));
                                    m.insert(String::from("upstream_dependencies"), json!(doc.upstream_dependencies(&ls.id)));
                                }
                            }
                        }
                        obj.insert(String::from("hooks"), json!([]));
                    }
                }
                Ok(val)
            }
            "doc.export" => {
                let doc = guard.document();
                let sid = params.get("sheet_id").and_then(Value::as_str).map(SheetId::new);
                let fmt = params.get("format").and_then(Value::as_str).unwrap_or("json");
                let format = match fmt {
                    "csv" => ExportArtifactFormat::Csv { options: Default::default(), tab_id: None, tab_index: None, tidy: false },
                    "tsv" => ExportArtifactFormat::Csv {
                        options: curvebook_format::CsvOptions { delimiter: '\t', ..Default::default() },
                        tab_id: None,
                        tab_index: None,
                        tidy: false,
                    },
                    "svg" => ExportArtifactFormat::Svg { options: Default::default() },
                    _ => ExportArtifactFormat::Json { pretty: false },
                };
                let art = export_document_artifact(
                    doc,
                    &ExportArtifactRequest { target: ExportTarget::AutoOrExplicit(sid), format, strict: false },
                    None,
                    "cb091",
                )
                .map_err(|e| e.to_string())?;
                Ok(json!({ "data_base64": encode_base64(&art.bytes) }))
            }
            other => Err(format!("unexpected method {other}")),
        }
    });

    // 1. command_run parity (create data sheets)
    for (label, args) in [
        (
            "create_col",
            json!({ "command_id": "sheet.createData", "params": { "sheet_id": "ds-col", "title": "Groups", "kind": "column", "rows": 4, "cols": 2 } }),
        ),
        (
            "create_xy",
            json!({ "command_id": "sheet.createData", "params": { "sheet_id": "ds-xy", "title": "Dose", "kind": "xy", "rows": 4, "cols": 1 } }),
        ),
    ] {
        let h = call_ok_json(&mut headless, "command_run", args.clone())?;
        let l = call_ok_json(&mut live, "command_run", args)?;
        assert_schema_parity(label, &h, &l, &["live_attach"])?;
    }

    // 2. command_batch parity (populate cells, run stats + fit, create graph + layout)
    let batch_args = json!({
        "atomic": true,
        "commands": [
            {
                "command_id": "table.setCells",
                "params": {
                    "sheet_id": "ds-col",
                    "edits": [
                        { "row": 0, "col": 0, "value": 10.0 }, { "row": 1, "col": 0, "value": 12.0 }, { "row": 2, "col": 0, "value": 11.0 },
                        { "row": 0, "col": 1, "value": 20.0 }, { "row": 1, "col": 1, "value": 22.0 }, { "row": 2, "col": 1, "value": 21.0 }
                    ]
                }
            },
            {
                "command_id": "table.setXCells",
                "params": {
                    "sheet_id": "ds-xy",
                    "edits": [{ "row": 0, "value": 1.0 }, { "row": 1, "value": 2.0 }, { "row": 2, "value": 3.0 }, { "row": 3, "value": 4.0 }]
                }
            },
            {
                "command_id": "table.setCells",
                "params": {
                    "sheet_id": "ds-xy",
                    "edits": [{ "row": 0, "col": 0, "value": 2.1 }, { "row": 1, "col": 0, "value": 4.0 }, { "row": 2, "col": 0, "value": 6.2 }, { "row": 3, "col": 0, "value": 8.1 }]
                }
            },
            { "command_id": "stats.run", "params": { "sheet_id": "res-t", "source_sheet_id": "ds-col", "kind": "unpaired_t_test" } },
            { "command_id": "fit.run", "params": { "sheet_id": "res-fit", "source_sheet_id": "ds-xy", "kind": "linear_regression" } },
            { "command_id": "graph.create", "params": { "sheet_id": "g-col", "data_sheet_id": "ds-col", "kind": "column" } },
            { "command_id": "layout.create", "params": { "sheet_id": "lay-1", "title": "Figure 1" } }
        ]
    });
    let h_batch = call_ok_json(&mut headless, "command_batch", batch_args.clone())?;
    let l_batch = call_ok_json(&mut live, "command_batch", batch_args)?;
    assert_schema_parity("canonical_batch", &h_batch, &l_batch, &[])?;
    assert_eq!(h_batch["count"], l_batch["count"]);

    // 3. doc_inspect parity across overview, detail levels, and every sheet kind
    for (label, args) in [
        ("inspect_overview_compact", json!({ "detail": "compact" })),
        ("inspect_overview_standard", json!({ "detail": "standard" })),
        ("inspect_overview_full", json!({ "detail": "full" })),
        ("inspect_data", json!({ "sheet_id": "ds-col", "include_cells": true })),
        ("inspect_result_stats", json!({ "sheet_id": "res-t", "include_cells": true })),
        ("inspect_result_fit", json!({ "sheet_id": "res-fit", "include_cells": true })),
        ("inspect_graph", json!({ "sheet_id": "g-col" })),
        ("inspect_layout", json!({ "sheet_id": "lay-1" })),
    ] {
        let h = call_ok_json(&mut headless, "doc_inspect", args.clone())?;
        let l = call_ok_json(&mut live, "doc_inspect", args)?;
        assert_schema_parity(label, &h, &l, &["mode", "control_port", "snapshot"])?;
    }

    // 4. resources/read parity
    for uri in ["sheet://ds-col", "sheet://res-t", "sheet://res-fit", "sheet://g-col"] {
        let h_resp = rpc_roundtrip(&mut headless, 20, "resources/read", json!({ "uri": uri }))?;
        let l_resp = rpc_roundtrip(&mut live, 21, "resources/read", json!({ "uri": uri }))?;
        let h_val: Value =
            serde_json::from_str(h_resp["result"]["contents"][0]["text"].as_str().ok_or("headless resource text")?).map_err(|e| e.to_string())?;
        let l_val: Value =
            serde_json::from_str(l_resp["result"]["contents"][0]["text"].as_str().ok_or("live resource text")?).map_err(|e| e.to_string())?;
        assert_schema_parity(uri, &h_val, &l_val, &[])?;
    }

    // 5. inline export parity (CSV, TSV, SVG)
    for (label, args) in [
        ("export_csv", json!({ "format": "csv", "sheet_id": "ds-col" })),
        ("export_tsv", json!({ "format": "tsv", "sheet_id": "ds-col" })),
        ("export_svg", json!({ "format": "svg", "sheet_id": "g-col" })),
    ] {
        let h_res = call_tool(&mut headless, "export", args.clone()).map_err(|e| format!("headless {label}: {e:?}"))?;
        let l_res = call_tool(&mut live, "export", args).map_err(|e| format!("live {label}: {e:?}"))?;
        assert_eq!(h_res.is_error, l_res.is_error, "{label}: is_error mismatch");
        assert!(!h_res.is_error, "{label}: expected success");
        assert_eq!(h_res.content.len(), l_res.content.len(), "{label}: content block count mismatch");
    }

    // 6. save_file parity
    let h_save = call_ok_json(&mut headless, "save_file", json!({ "path": headless_save.display().to_string() }))?;
    let l_save = call_ok_json(&mut live, "save_file", json!({ "path": live_save.display().to_string() }))?;
    assert_schema_parity("save_file", &h_save, &l_save, &["mode", "control_port"])?;
    assert!(headless_save.is_file() && live_save.is_file());

    // 7. Error-path and atomic-rollback parity
    let h_err_batch = call_err_json(
        &mut headless,
        "command_batch",
        json!({
            "atomic": true,
            "commands": [
                { "command_id": "sheet.rename", "params": { "sheet_id": "ds-col", "title": "RenamedBeforeFail" } },
                { "command_id": "nonexistent.command", "params": {} }
            ]
        }),
    )?;
    let l_err_batch = call_err_json(
        &mut live,
        "command_batch",
        json!({
            "atomic": true,
            "commands": [
                { "command_id": "sheet.rename", "params": { "sheet_id": "ds-col", "title": "RenamedBeforeFail" } },
                { "command_id": "nonexistent.command", "params": {} }
            ]
        }),
    )?;
    assert_eq!(
        (&h_err_batch["atomic"], &h_err_batch["failed_index"], &h_err_batch["failed_command_id"], &h_err_batch["rolled_back"]),
        (&l_err_batch["atomic"], &l_err_batch["failed_index"], &l_err_batch["failed_command_id"], &l_err_batch["rolled_back"])
    );

    Ok(())
}

/// Desktop stand-in that runs engine commands, batches and inspection on a real session.
fn live_session_state(desktop: &Arc<Mutex<Session>>) -> Result<McpServerState, String> {
    let desktop = Arc::clone(desktop);
    Ok(McpServerState::with_control_port(49377)?.with_control_handler(move |method, params| {
        let mut session = desktop.lock_or_recover().map_err(|e| format!("lock: {e}"))?;
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let mut run = |step: &Value| {
            let id = step.get("command_id").and_then(Value::as_str).unwrap_or_default();
            let step_params = step.get("params").cloned().unwrap_or_else(|| json!({}));
            session.execute_with_caller(id, step_params, Caller::Control, &cancel).map_err(|e| format!("{}: {}", e.code.as_str(), e.message()))
        };
        match method {
            "engine.execute" => run(&params).map(|out| json!({ "command_id": out.command_id, "mutated": out.mutated, "payload": out.payload })),
            "command.batch" => {
                for step in params.get("commands").and_then(Value::as_array).into_iter().flatten() {
                    run(step)?;
                }
                Ok(json!({ "atomic": false, "count": 0, "results": [] }))
            }
            "doc.inspect" => {
                let sheets: Vec<Value> = session.document().data_sheets.iter().map(|s| json!({ "id": s.id.as_str(), "title": s.title })).collect();
                Ok(json!({ "title": session.document().title, "dirty": false, "data_sheets": sheets, "sheets": sheets }))
            }
            other => Err(format!("unexpected live method {other}")),
        }
    }))
}

#[test]
fn live_attach_announces_sheets_from_a_failed_batch_and_a_new_project() -> TestResult {
    let desktop = Arc::new(Mutex::named("test.live_inventory.desktop", Session::new()));
    let announced = |state: &mut McpServerState, name: &str, arguments: Value| -> TestResult<bool> {
        let request = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": name, "arguments": arguments } });
        let mut output = Vec::new();
        curvebook_mcp::serve(&mut std::io::Cursor::new(format!("{request}\n")), &mut output, state).map_err(|e| format!("serve: {e}"))?;
        Ok(String::from_utf8_lossy(&output).contains("notifications/resources/list_changed"))
    };
    let mut state = live_session_state(&desktop)?;
    let first = json!({ "atomic": true, "commands": [{ "command_id": "sheet.createData", "params": { "sheet_id": "old", "title": "Old" } }] });
    let _ = announced(&mut state, "run_command_batch", first)?;
    assert!(announced(&mut state, "create_project", json!({ "title": "Empty" }))?);
    // The first step stays when the second one fails.
    let batch = json!({ "commands": [
        { "command_id": "sheet.createData", "params": { "sheet_id": "kept", "title": "Kept" } },
        { "command_id": "nonexistent.command", "params": {} }
    ] });
    assert!(announced(&mut state, "run_command_batch", batch)?);
    Ok(())
}

#[test]
fn live_create_project_leaves_the_refusal_to_the_desktop() -> TestResult {
    let desktop = Arc::new(Mutex::named("test.live_new_project.desktop", Session::new()));
    {
        let mut session = desktop.lock_or_recover().map_err(|e| format!("lock: {e}"))?;
        session.execute("sheet.createData", json!({ "sheet_id": "edit", "title": "Edit" })).map_err(|e| e.to_string())?;
    }
    // The stand-in reports a clean project, as if the edit came right after the inspection.
    let mut state = live_session_state(&desktop)?;
    let refused = call_tool(&mut state, "create_project", json!({ "title": "New", "discard_unsaved": false })).map_err(|e| format!("{e:?}"))?;
    assert!(refused.is_error);
    assert_eq!(desktop.lock_or_recover().map_err(|e| format!("lock: {e}"))?.document().data_sheets.len(), 1, "the edit must survive");
    let created = call_ok_json(&mut state, "create_project", json!({ "title": "New" }))?;
    assert_eq!(created["discarded_unsaved"], json!(true));
    Ok(())
}
