use std::collections::BTreeSet;

use curvebook_engine::cmd::{CommandGroup, Effects, registry};
use serde_json::{Value, json};

use curvebook_platform::base64::encode as encode_base64;

use super::{McpServerState, ToolAnnotations, ToolCallError, call_tool, list_tools, list_tools_for_state, run_guarded_tool};
use crate::toolsets::command_id_to_mcp_tool_name;
use crate::ui_catalog::UI_COMMANDS;

#[test]
fn base64_matches_rfc4648_vectors() {
    assert_eq!(encode_base64(b""), "");
    assert_eq!(encode_base64(b"f"), "Zg==");
    assert_eq!(encode_base64(b"fo"), "Zm8=");
    assert_eq!(encode_base64(b"foo"), "Zm9v");
    assert_eq!(encode_base64(b"foob"), "Zm9vYg==");
    assert_eq!(encode_base64(b"fooba"), "Zm9vYmE=");
    assert_eq!(encode_base64(b"foobar"), "Zm9vYmFy");
}

#[test]
fn list_tools_exposes_all_default_verb_noun_tools() {
    let names: Vec<String> = list_tools().into_iter().map(|t| t.name).collect();
    assert_eq!(
        names,
        vec![
            "create_project",
            "inspect_project",
            "audit_project",
            "open_file",
            "save_file",
            "list_commands",
            "run_command",
            "run_command_batch",
            "render_preview",
            "export_file",
            "list_toolsets",
            "enable_toolset",
        ]
    );
    // Every core tool uses snake_case verb_noun naming (at least one underscore, lowercase ASCII).
    for name in &names {
        assert!(name.contains('_'), "core tool `{name}` must not be a bare verb");
        assert!(name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'), "core tool `{name}` must be snake_case");
    }
}

#[test]
fn per_command_mcp_names_are_valid_and_collision_free() {
    let mut seen: BTreeSet<String> = list_tools().into_iter().map(|t| t.name).collect();
    for gui_name in crate::gui_tools::GUI_TOOL_NAMES {
        assert!(seen.insert(gui_name.to_owned()), "collision between core tools and gui tool '{gui_name}'");
    }
    for spec in registry().specs() {
        let normalized = command_id_to_mcp_tool_name(spec.id);
        assert!(!normalized.is_empty(), "empty MCP tool name for {}", spec.id);
        assert!(
            normalized.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'),
            "invalid MCP tool name '{}' for '{}'",
            normalized,
            spec.id
        );
        assert!(seen.insert(normalized.clone()), "collision on MCP tool name '{normalized}' for '{}'", spec.id);
    }
    assert_eq!(command_id_to_mcp_tool_name("sheet.createData"), "sheet_create_data");
    assert_eq!(command_id_to_mcp_tool_name("table.setXCells"), "table_set_x_cells");
    assert_eq!(command_id_to_mcp_tool_name("graph.exportSvg"), "graph_export_svg");
}

#[test]
fn annotations_match_engine_effects_flags() {
    let mut state = McpServerState::new();
    call_tool(&mut state, "enable_toolset", json!({ "group": "all" })).expect("enable all");
    let tools = list_tools_for_state(&state);
    for spec in registry().specs() {
        let mcp_name = command_id_to_mcp_tool_name(spec.id);
        let tool = tools.iter().find(|t| t.name == mcp_name).expect("per-command tool");
        let expected = ToolAnnotations {
            read_only_hint: spec.effects.read_only_hint(),
            destructive_hint: spec.effects.destructive_hint(),
            idempotent_hint: spec.effects.contains(Effects::IDEMPOTENT),
            open_world_hint: spec.effects.intersects(Effects::READS_FILESYSTEM.with(Effects::WRITES_FILESYSTEM).with(Effects::LAUNCHES_PROCESS)),
        };
        assert_eq!(tool.annotations, expected, "annotation mismatch for {}", spec.id);
    }
}

#[test]
fn command_list_merges_engine_and_ui_commands_with_ui_flag() {
    let mut state = McpServerState::new();
    let res = call_tool(&mut state, "command_list", json!({})).expect("command_list");
    assert!(!res.is_error);
    assert!(res.structured_content.is_some());
    let super::ContentBlock::Text { text } = &res.content[0] else {
        panic!("expected text block");
    };
    let parsed: Value = serde_json::from_str(text).expect("json");
    let list = parsed["commands"].as_array().expect("commands array");

    for spec in UI_COMMANDS {
        let entry = list.iter().find(|c| c["id"] == spec.id).expect("ui command entry");
        assert_eq!(entry["ui"], json!(true));
        assert_eq!(entry["summary"], json!(spec.summary));
    }
    let non_ui = list.iter().find(|c| c["id"] == "sheet.createData").expect("engine command");
    assert_eq!(non_ui["ui"], json!(false));
    assert_eq!(non_ui["group"], json!(CommandGroup::Sheet.as_str()));
}

#[test]
fn r1_s12_09_headless_command_list_marks_ui_unavailable() {
    let mut state = McpServerState::new();
    let res = call_tool(&mut state, "command_list", json!({})).expect("command_list");
    let parsed = res.structured_content.expect("structured_content");
    assert_eq!(parsed["live_attached"], json!(false));
    assert_eq!(parsed["mode"], json!("headless"));

    let list = parsed["commands"].as_array().expect("commands array");
    let engine_entry = list.iter().find(|c| c["id"] == "sheet.createData").expect("engine command");
    assert_eq!(engine_entry["ui"], json!(false));
    assert_eq!(engine_entry["available"], json!(true));
    assert!(engine_entry.get("requires_live_attach").is_none());

    for spec in UI_COMMANDS {
        let ui_entry = list.iter().find(|c| c["id"] == spec.id).expect("ui entry");
        assert_eq!(ui_entry["ui"], json!(true));
        assert_eq!(ui_entry["available"], json!(false));
        assert_eq!(ui_entry["requires_live_attach"], json!(true));
    }
}

#[test]
fn r1_s12_07_csv_export_with_tab_id_defaults_tidy_false_and_rejects_tidy_true() {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, DataSheet, DescriptiveSpec, ProjectDocument, ResultCell, ResultSheet, ResultStatus, ResultTab, ResultTabKind,
        SubcolumnMode, TableArchetype, XyTable,
    };
    use curvebook_engine::Session;

    let mut doc = ProjectDocument::new("Tab Export Doc").expect("doc");
    let xy = XyTable::new(SubcolumnMode::Single, 1, 2).expect("xy");
    let ds = DataSheet::new("ds-1", "InputData", TableArchetype::Xy(xy)).expect("ds");
    doc.data_sheets.push(ds);
    doc.active_sheet_id = Some(curvebook_doc::SheetId::new("ds-1"));

    let spec = AnalysisSpec::new("res-1", "ds-1", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).expect("spec");
    let mut rs = ResultSheet::new(spec).expect("rs");
    rs.status = ResultStatus::UpToDate;
    rs.tabs.push(ResultTab {
        id: String::from("tab-alpha"),
        title: String::from("Alpha Tab"),
        kind: ResultTabKind::DescriptiveSummary,
        column_headers: vec![String::from("AlphaHeader")],
        row_labels: vec![String::from("AlphaMetric")],
        rows: vec![vec![ResultCell::Number { value: 11.0, prefix: None, units: None }]],
        footnotes: Vec::new(),
    });
    rs.tabs.push(ResultTab {
        id: String::from("tab-beta"),
        title: String::from("Beta Tab"),
        kind: ResultTabKind::MainSummary,
        column_headers: vec![String::from("BetaHeader")],
        row_labels: vec![String::from("BetaMetric")],
        rows: vec![vec![ResultCell::Number { value: 22.0, prefix: None, units: None }]],
        footnotes: Vec::new(),
    });
    doc.result_sheets.push(rs);

    let mut state = McpServerState::from_session(Session::from_document(doc));

    // Passing `sheet_id` + `tab_id` with `tidy` omitted must default `tidy` to false and export only `tab-beta`.
    let exp_beta_explicit = call_tool(&mut state, "export", json!({ "format": "csv", "sheet_id": "res-1", "tab_id": "tab-beta" }))
        .expect("export explicit sheet_id + tab-beta");
    assert!(!exp_beta_explicit.is_error, "unexpected error: {exp_beta_explicit:?}");
    let super::ContentBlock::Text { text: beta_csv } = &exp_beta_explicit.content[0] else {
        panic!("expected csv text block");
    };
    assert!(beta_csv.contains("BetaHeader") && beta_csv.contains("BetaMetric") && beta_csv.contains("22"), "got: {beta_csv}");
    assert!(!beta_csv.contains("AlphaHeader"), "unexpected alpha header in tab-beta CSV: {beta_csv}");

    // Omitting both `sheet_id` and `tidy` while active sheet is a DataSheet must resolve the ResultSheet owning `tab_id`.
    let exp_beta_implicit =
        call_tool(&mut state, "export", json!({ "format": "csv", "tab_id": "tab-beta" })).expect("export implicit sheet + tab-beta");
    assert!(!exp_beta_implicit.is_error, "unexpected error: {exp_beta_implicit:?}");
    let super::ContentBlock::Text { text: beta_implicit_csv } = &exp_beta_implicit.content[0] else {
        panic!("expected csv text block");
    };
    assert_eq!(beta_implicit_csv, beta_csv);

    let exp_alpha = call_tool(&mut state, "export", json!({ "format": "csv", "tab_id": "tab-alpha" })).expect("export tab-alpha");
    assert!(!exp_alpha.is_error, "unexpected error: {exp_alpha:?}");
    let super::ContentBlock::Text { text: alpha_csv } = &exp_alpha.content[0] else {
        panic!("expected csv text block");
    };
    assert!(alpha_csv.contains("AlphaHeader") && alpha_csv.contains("AlphaMetric") && alpha_csv.contains("11"), "got: {alpha_csv}");
    assert!(!alpha_csv.contains("BetaHeader"), "unexpected beta header in tab-alpha CSV: {alpha_csv}");

    // Omitting both `tab_id` and `tidy` on a ResultSheet preserves default tidy export across all tabs.
    let exp_tidy = call_tool(&mut state, "export", json!({ "format": "csv", "sheet_id": "res-1" })).expect("export tidy");
    assert!(!exp_tidy.is_error);
    let super::ContentBlock::Text { text: tidy_csv } = &exp_tidy.content[0] else {
        panic!("expected csv text block");
    };
    assert!(tidy_csv.contains("tab-alpha") && tidy_csv.contains("tab-beta"), "expected tidy multi-tab CSV, got: {tidy_csv}");

    // Explicit `tidy: true` + `tab_id` must be rejected with InvalidParams.
    let err = call_tool(&mut state, "export", json!({ "format": "csv", "tab_id": "tab-beta", "tidy": true }))
        .expect_err("explicit tidy: true with tab_id must fail");
    assert!(matches!(err, ToolCallError::InvalidParams(_)), "unexpected error variant: {err:?}");

    // Specifying `tab_id` while forcing `sheet_id` to a DataSheet must error clearly rather than ignoring `tab_id`.
    let wrong_sheet = call_tool(&mut state, "export", json!({ "format": "csv", "sheet_id": "ds-1", "tab_id": "tab-beta" })).expect("error tool call");
    assert!(wrong_sheet.is_error, "expected error for tab_id against DataSheet");
}

#[test]
fn unknown_tool_and_bad_params_return_protocol_errors() {
    let mut state = McpServerState::new();
    assert!(matches!(call_tool(&mut state, "nonexistent", json!({})), Err(ToolCallError::UnknownTool(_))));
    assert!(matches!(call_tool(&mut state, "sheet_create_data", json!({})), Err(ToolCallError::UnknownTool(_))));
    assert!(matches!(call_tool(&mut state, "command_run", json!({})), Err(ToolCallError::InvalidParams(_))));
    assert!(matches!(call_tool(&mut state, "export", json!({"format": "bmp"})), Err(ToolCallError::InvalidParams(_))));
}

#[test]
#[allow(clippy::panic)]
fn run_guarded_converts_panics_into_structured_internal_panic_result() {
    let res = run_guarded_tool("test_panic", || panic!("simulated boom")).expect("recovered panic");
    assert!(res.is_error);
    let payload = res.structured_content.expect("structured error content");
    assert_eq!(payload["code"], json!("internal_panic"));
    assert_eq!(payload["category"], json!("internal"));
    assert!(payload["message"].as_str().is_some_and(|m| m.contains("simulated boom")));
}

#[test]
fn live_control_wire_protocol_validates_id_ok_and_size_caps() {
    use std::io::Cursor;

    let mut outbound = Vec::new();
    let mut inbound = Cursor::new(br#"{"id":"mcp-1","ok":true,"result":{"navigator_open":true}}"#.as_slice());
    let ok = super::live_control::send_control_on_io(&mut inbound, &mut outbound, "ui.navigator.toggle", json!({}), 1024).expect("control ok");
    assert_eq!(ok["navigator_open"], json!(true));
    let sent: Value = serde_json::from_slice(&outbound).expect("outbound jsonl");
    assert_eq!(sent, json!({"id": "mcp-1", "method": "ui.navigator.toggle", "params": {}}));

    let mut outbound = Vec::new();
    let mut bad_id = Cursor::new(br#"{"id":"wrong-id","ok":true,"result":{}}"#.as_slice());
    assert!(super::live_control::send_control_on_io(&mut bad_id, &mut outbound, "ping", json!({}), 1024).is_err());

    let mut outbound = Vec::new();
    let mut err_resp = Cursor::new(br#"{"id":"mcp-1","ok":false,"error":"denied"}"#.as_slice());
    let err = super::live_control::send_control_on_io(&mut err_resp, &mut outbound, "ping", json!({}), 1024).expect_err("control error");
    assert!(err.contains("denied"));

    let mut outbound = Vec::new();
    let huge = vec![b'a'; 256];
    let mut huge_cur = Cursor::new(huge.as_slice());
    assert!(super::live_control::send_control_on_io(&mut huge_cur, &mut outbound, "ping", json!({}), 64).is_err());

    // Detailed error parsing preserves structured error_detail codes and disabled heuristics.
    let mut outbound = Vec::new();
    let mut policy_err = Cursor::new(
        br#"{"id":"mcp-1","ok":false,"error":"blocked","error_detail":{"code":"path_escape","category":"policy","message":"outside workdir","retryable":false,"remediation":"Use a path inside workdir","details":{"remote":true}}}"#.as_slice(),
    );
    let parsed = super::live_control::send_control_envelope_on_io(&mut policy_err, &mut outbound, None, "ui.invoke_menu", json!({}), 4096)
        .expect_err("structured detail err");
    assert_eq!(parsed.code, curvebook_doc::ErrorCode::PathEscape);
    assert_eq!(parsed.remediation.as_deref(), Some("Use a path inside workdir"));

    let mut outbound = Vec::new();
    let mut disabled_err = Cursor::new(br#"{"id":"mcp-1","ok":false,"error":"control is disabled"}"#.as_slice());
    let fallback = super::live_control::send_control_envelope_on_io(&mut disabled_err, &mut outbound, None, "ui.switch_tab", json!({}), 4096)
        .expect_err("disabled heuristic");
    assert_eq!(fallback.code, curvebook_doc::ErrorCode::Conflict);
}

fn assert_mutual_handshake_wire_envelope() {
    use std::io::Cursor;

    let client_nonce = [0x42_u8; curvebook_platform::CONTROL_AUTH_NONCE_BYTES];
    let server_nonce = [0x99_u8; curvebook_platform::CONTROL_AUTH_NONCE_BYTES];
    let auth = curvebook_platform::ControlAuth::from_token("secret-token-0042").expect("auth");
    let server_proof_hex = curvebook_platform::encode_hex_32(&auth.server_proof(&client_nonce, &server_nonce));
    let server_nonce_hex = curvebook_platform::encode_hex_32(&server_nonce);
    let expected_client_proof_hex = curvebook_platform::encode_hex_32(&auth.client_proof(&client_nonce, &server_nonce));
    let handshake_reply = format!(
        "{{\"id\":\"mcp-auth-1\",\"ok\":true,\"result\":{{\"server_nonce\":\"{server_nonce_hex}\",\"server_proof\":\"{server_proof_hex}\"}}}}\n\
         {{\"id\":\"mcp-auth-2\",\"ok\":true,\"result\":{{\"authenticated\":true}}}}\n\
         {{\"id\":\"mcp-1\",\"ok\":true,\"result\":{{\"ok\":true}}}}\n"
    );
    let mut outbound = Vec::new();
    let mut inbound = Cursor::new(handshake_reply.as_bytes());
    let res = super::live_control::send_control_with_nonce_on_io(
        &mut inbound,
        &mut outbound,
        Some("secret-token-0042"),
        client_nonce,
        "ping",
        json!({}),
        1024,
    )
    .expect("token ok");
    assert_eq!(res["ok"], json!(true));
    let wire_text = std::str::from_utf8(&outbound).expect("utf8 wire");
    assert!(!wire_text.contains("secret-token-0042"), "raw bearer token must never be transmitted on the wire: {wire_text}");
    let sent_lines: Vec<Value> = wire_text.lines().map(|l| serde_json::from_str(l).expect("sent json")).collect();
    assert_eq!(sent_lines.len(), 3);
    assert_eq!(
        sent_lines[0],
        json!({"id": "mcp-auth-1", "method": "auth_challenge", "params": {"client_nonce": curvebook_platform::encode_hex_32(&client_nonce)}})
    );
    assert_eq!(sent_lines[1], json!({"id": "mcp-auth-2", "method": "auth_response", "params": {"client_proof": expected_client_proof_hex}}));
    assert_eq!(sent_lines[2], json!({"id": "mcp-1", "method": "ping", "params": {}}));
}

#[test]
fn live_control_token_validation_file_discovery_and_wire_envelope() {
    use std::ffi::OsString;
    use std::io::Cursor;

    assert!(McpServerState::with_control_port(41234).expect("control port").with_control_token("").is_err());
    assert!(McpServerState::with_control_port(41234).expect("control port").with_control_token("bad token with space").is_err());
    assert!(McpServerState::with_control_port(41234).expect("control port").with_control_token("bad\nline").is_err());
    let mut state = McpServerState::with_control_port(41234).expect("control port");
    state.set_control_token(Some("secret-token-0042")).expect("valid token");
    assert_eq!(state.control_token(), Some("secret-token-0042"));
    assert!(!format!("{state:?}").contains("secret-token-0042"), "Debug output must not leak token");

    assert_mutual_handshake_wire_envelope();

    // Unauthorized control response maps cleanly to BadInput with remediation.
    let mut outbound = Vec::new();
    let mut unauth = Cursor::new(
        br#"{"id":"mcp-auth-1","ok":false,"error":"invalid token","error_detail":{"code":"unauthorized","message":"invalid or missing control authentication token"}}"#
            .as_slice(),
    );
    let err = super::live_control::send_control_with_token_on_io(&mut unauth, &mut outbound, Some("wrong-token-000001"), "ping", json!({}), 4096)
        .expect_err("unauthorized");
    assert_eq!(err.code, curvebook_doc::ErrorCode::BadInput);
    assert!(err.remediation.as_deref().is_some_and(|r| r.contains("--control-token-file")));
    // 0.3.0 and older answer the first handshake step this way whatever the token is.
    assert!(err.remediation.as_deref().is_some_and(|r| r.contains("older than this client")), "{err:?}");

    // Platform token file discovery and CURVEBOOK_CONTROL_TOKEN precedence.
    let tmp_dir = std::env::temp_dir().join(format!("cb_mcp_tok_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).expect("tempdir");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp_dir, std::fs::Permissions::from_mode(0o700)).expect("chmod tempdir 0700");
    }
    let port = 52411;
    let fake_env = |key: &str| -> Option<std::ffi::OsString> {
        match key {
            "HOME" | "USERPROFILE" | "APPDATA" | "XDG_CONFIG_HOME" => Some(tmp_dir.as_os_str().to_os_string()),
            _ => None,
        }
    };
    assert_eq!(super::live_control::resolve_default_control_token_with_env(port, &fake_env).expect("missing file ok"), None);

    let tok_path = super::live_control::control_token_file_path_with_env(port, &fake_env).expect("token path");
    curvebook_platform::private_fs::write_private_secret_file(&tok_path, b"file-token-000099\n").expect("write private token file");
    assert_eq!(
        super::live_control::resolve_default_control_token_with_env(port, &fake_env).expect("read token file"),
        Some(String::from("file-token-000099"))
    );

    let env_override = |key: &str| -> Option<OsString> {
        if key == "CURVEBOOK_CONTROL_TOKEN" {
            return Some(OsString::from("env-token-0000077"));
        }
        fake_env(key)
    };
    assert_eq!(
        super::live_control::resolve_default_control_token_with_env(port, &env_override).expect("env token"),
        Some(String::from("env-token-0000077"))
    );

    // When HOME/XDG are unset on Unix, MCP resolves a UID-scoped path (never shared `/tmp/curvebook`)
    // and rejects symlinked fallback directories, permissive token files, and group-writable/symlinked config dirs.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        // Permissive 0o644 / 0o660 / symlinked control-{port}.token files must be rejected.
        std::fs::set_permissions(&tok_path, std::fs::Permissions::from_mode(0o644)).expect("chmod 0644");
        assert!(super::live_control::resolve_default_control_token_with_env(port, &fake_env).is_err());
        std::fs::set_permissions(&tok_path, std::fs::Permissions::from_mode(0o660)).expect("chmod 0660");
        assert!(super::live_control::resolve_default_control_token_with_env(port, &fake_env).is_err());
        std::fs::set_permissions(&tok_path, std::fs::Permissions::from_mode(0o600)).expect("restore 0600");

        let real_tok_target = tmp_dir.join("real-token.txt");
        std::fs::write(&real_tok_target, "sym-token-0000088\n").expect("write target");
        std::fs::set_permissions(&real_tok_target, std::fs::Permissions::from_mode(0o600)).expect("chmod target 0600");
        let sym_cfg = tmp_dir.join("sym-tok-cfg");
        std::fs::create_dir_all(&sym_cfg).expect("sym cfg");
        std::fs::set_permissions(&sym_cfg, std::fs::Permissions::from_mode(0o700)).expect("chmod 0700");
        std::os::unix::fs::symlink(&real_tok_target, sym_cfg.join(format!("control-{port}.token"))).expect("symlink token");
        let sym_cfg_os = OsString::from(&sym_cfg);
        assert!(
            super::live_control::resolve_default_control_token_with_env(port, &|k| {
                if k == "CURVEBOOK_CONFIG_DIR" { Some(sym_cfg_os.clone()) } else { None }
            })
            .is_err()
        );

        // Group-writable (0o775) and symlinked CURVEBOOK_CONFIG_DIR must be rejected.
        let gw_cfg = tmp_dir.join("gw-cfg");
        std::fs::create_dir_all(&gw_cfg).expect("gw cfg");
        std::fs::set_permissions(&gw_cfg, std::fs::Permissions::from_mode(0o775)).expect("chmod 0775");
        let gw_os = OsString::from(&gw_cfg);
        assert!(super::live_control::resolve_config_dir_with_env(&|k| if k == "CURVEBOOK_CONFIG_DIR" { Some(gw_os.clone()) } else { None }).is_err());

        let tok_parent = tok_path.parent().expect("parent");
        let sym_dir = tmp_dir.join("sym-cfg-dir");
        std::os::unix::fs::symlink(tok_parent, &sym_dir).expect("symlink cfg dir");
        let sym_dir_os = OsString::from(&sym_dir);
        assert!(
            super::live_control::resolve_config_dir_with_env(&|k| { if k == "CURVEBOOK_CONFIG_DIR" { Some(sym_dir_os.clone()) } else { None } })
                .is_err()
        );

        let unset_tmp = tmp_dir.join("unset-home-tmp");
        std::fs::create_dir_all(&unset_tmp).expect("unset tmp");
        let unset_os = OsString::from(&unset_tmp);
        let uid_path = super::live_control::resolve_config_dir_with_env(&|key| {
            if key == "TMPDIR" { Some(unset_os.clone()) } else { None }
        })
        .expect("uid fallback");
        assert_ne!(uid_path, std::env::temp_dir().join("curvebook"));
        assert!(uid_path.to_string_lossy().contains("curvebook-uid-"));

        let decoy = tmp_dir.join("sym-decoy");
        std::fs::create_dir_all(&decoy).expect("decoy");
        let uid_root_name = uid_path.iter().find(|part| part.to_string_lossy().starts_with("curvebook-uid-")).expect("uid dir component");
        std::os::unix::fs::symlink(&decoy, unset_tmp.join(uid_root_name)).expect("symlink");
        assert!(super::live_control::resolve_config_dir_with_env(&|key| if key == "TMPDIR" { Some(unset_os.clone()) } else { None }).is_err());

        let rt_dir = tmp_dir.join("xdg-rt-bad");
        std::fs::create_dir_all(&rt_dir).expect("rt dir");
        std::fs::set_permissions(&rt_dir, std::fs::Permissions::from_mode(0o755)).expect("chmod 0755");
        let rt_os = OsString::from(&rt_dir);
        assert!(super::live_control::resolve_config_dir_with_env(&|key| if key == "XDG_RUNTIME_DIR" { Some(rt_os.clone()) } else { None }).is_err());
    }

    #[cfg(windows)]
    {
        // Permissive Windows CURVEBOOK_CONFIG_DIR granting BUILTIN\Users RX must be rejected.
        let shared_cfg = tmp_dir.join("win-shared-cfg");
        std::fs::create_dir_all(&shared_cfg).expect("win shared cfg");
        let shared_cfg_str = shared_cfg.to_str().expect("utf8 shared cfg");
        let grant_dir = curvebook_platform::ProcessCommand::new("icacls")
            .args([shared_cfg_str, "/grant", "*S-1-5-32-545:(OI)(CI)(RX)"])
            .run()
            .expect("icacls grant dir");
        assert!(grant_dir.success, "icacls grant dir failed: {}", String::from_utf8_lossy(&grant_dir.stderr));
        let shared_cfg_os = OsString::from(&shared_cfg);
        assert!(
            super::live_control::resolve_config_dir_with_env(&|k| { if k == "CURVEBOOK_CONFIG_DIR" { Some(shared_cfg_os.clone()) } else { None } })
                .is_err()
        );
        assert!(
            super::live_control::resolve_default_control_token_with_env(port, &|k| {
                if k == "CURVEBOOK_CONFIG_DIR" { Some(shared_cfg_os.clone()) } else { None }
            })
            .is_err()
        );

        // Permissive Windows control-{port}.token file granting BUILTIN\Users R inside a private dir must be rejected.
        let priv_cfg = tmp_dir.join("win-priv-cfg");
        let priv_tok = curvebook_platform::private_fs::control_token_file_path(&priv_cfg, port);
        curvebook_platform::private_fs::write_private_secret_file(&priv_tok, b"win-secret-token\n").expect("write win token");
        let priv_tok_str = priv_tok.to_str().expect("utf8 priv tok");
        let grant_file =
            curvebook_platform::ProcessCommand::new("icacls").args([priv_tok_str, "/grant", "*S-1-5-32-545:(R)"]).run().expect("icacls grant file");
        assert!(grant_file.success, "icacls grant file failed: {}", String::from_utf8_lossy(&grant_file.stderr));
        let priv_cfg_os = OsString::from(&priv_cfg);
        assert!(
            super::live_control::resolve_default_control_token_with_env(port, &|k| {
                if k == "CURVEBOOK_CONFIG_DIR" { Some(priv_cfg_os.clone()) } else { None }
            })
            .is_err()
        );
    }

    // Verify heavy synchronous control methods receive longer IO timeouts and env override works.
    assert_eq!(super::live_control::io_timeout_for_method_with_env("ping", &|_| None).expect("ping timeout"), std::time::Duration::from_secs(30));
    assert_eq!(
        super::live_control::io_timeout_for_method_with_env("doc.export", &|_| None).expect("doc.export timeout"),
        std::time::Duration::from_secs(120)
    );
    assert_eq!(
        super::live_control::io_timeout_for_method_with_env("command.batch", &|_| None).expect("command.batch timeout"),
        std::time::Duration::from_secs(120)
    );
    assert_eq!(
        super::live_control::io_timeout_for_method_with_env("project.open", &|_| None).expect("project.open timeout"),
        std::time::Duration::from_secs(120)
    );
    assert_eq!(
        super::live_control::io_timeout_for_method_with_env("project.merge", &|_| None).expect("project.merge timeout"),
        std::time::Duration::from_secs(120)
    );
    assert_eq!(
        super::live_control::io_timeout_for_method_with_env("doc.export", &|k| {
            if k == "CURVEBOOK_CONTROL_IO_TIMEOUT_MS" { Some(OsString::from("45000")) } else { None }
        })
        .expect("env override timeout"),
        std::time::Duration::from_millis(45_000)
    );
    assert!(
        super::live_control::io_timeout_for_method_with_env("ping", &|k| {
            if k == "CURVEBOOK_CONTROL_IO_TIMEOUT_MS" { Some(OsString::from("0")) } else { None }
        })
        .is_err()
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn live_control_rejects_mismatched_auth_response_id() {
    use std::io::Cursor;

    let large_params = json!({ "blob": "x".repeat(40 * 1024) });
    let client_nonce = [0x42_u8; curvebook_platform::CONTROL_AUTH_NONCE_BYTES];
    let server_nonce = [0x77_u8; curvebook_platform::CONTROL_AUTH_NONCE_BYTES];
    let auth = curvebook_platform::ControlAuth::from_token("secret-token-0042").expect("auth");
    let server_proof_hex = curvebook_platform::encode_hex_32(&auth.server_proof(&client_nonce, &server_nonce));
    let server_nonce_hex = curvebook_platform::encode_hex_32(&server_nonce);

    // Mismatched `mcp-auth-1` id is rejected before sending auth_response.
    let mut outbound = Vec::new();
    let mut inbound = Cursor::new(
        br#"{"id":"wrong-auth-id","ok":true,"result":{"authenticated":true}}
{"id":"mcp-1","ok":true,"result":{"ok":true}}
"#
        .as_slice(),
    );
    let err = super::live_control::send_control_with_nonce_on_io(
        &mut inbound,
        &mut outbound,
        Some("secret-token-0042"),
        client_nonce,
        "engine.execute",
        large_params.clone(),
        4096,
    )
    .expect_err("mismatched mcp-auth-1 id must be rejected");
    assert_eq!(err.code, curvebook_doc::ErrorCode::CorruptData);
    assert!(err.message.contains("mismatched control auth response id"), "unexpected error: {}", err.message);

    // Mismatched `mcp-auth-2` id is also rejected.
    let bad_resp2 = format!(
        "{{\"id\":\"mcp-auth-1\",\"ok\":true,\"result\":{{\"server_nonce\":\"{server_nonce_hex}\",\"server_proof\":\"{server_proof_hex}\"}}}}\n\
         {{\"id\":\"wrong-auth-2\",\"ok\":true,\"result\":{{\"authenticated\":true}}}}\n"
    );
    let mut outbound_bad2 = Vec::new();
    let mut inbound_bad2 = Cursor::new(bad_resp2.as_bytes());
    let err2 = super::live_control::send_control_with_nonce_on_io(
        &mut inbound_bad2,
        &mut outbound_bad2,
        Some("secret-token-0042"),
        client_nonce,
        "engine.execute",
        large_params.clone(),
        4096,
    )
    .expect_err("mismatched mcp-auth-2 id must be rejected");
    assert_eq!(err2.code, curvebook_doc::ErrorCode::CorruptData);
    assert!(err2.message.contains("mismatched control auth response id"), "unexpected error: {}", err2.message);

    // Matching `mcp-auth-1` + `mcp-auth-2` followed by matching `mcp-1` succeeds cleanly.
    let ok_stream = format!(
        "{{\"id\":\"mcp-auth-1\",\"ok\":true,\"result\":{{\"server_nonce\":\"{server_nonce_hex}\",\"server_proof\":\"{server_proof_hex}\"}}}}\n\
         {{\"id\":\"mcp-auth-2\",\"ok\":true,\"result\":{{\"authenticated\":true}}}}\n\
         {{\"id\":\"mcp-1\",\"ok\":true,\"result\":{{\"accepted\":true}}}}\n"
    );
    let mut outbound_ok = Vec::new();
    let mut inbound_ok = Cursor::new(ok_stream.as_bytes());
    let ok = super::live_control::send_control_with_nonce_on_io(
        &mut inbound_ok,
        &mut outbound_ok,
        Some("secret-token-0042"),
        client_nonce,
        "engine.execute",
        large_params,
        4096,
    )
    .expect("matching auth_challenge + auth_response ids succeed");
    assert_eq!(ok["accepted"], json!(true));
}

#[test]
fn live_control_port_squatter_rejected_without_sending_auth_response_or_token() {
    use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::sync::mpsc;
    use std::thread;
    use std::time::Duration;

    let listener = match TcpListener::bind("127.0.0.1:0") {
        Ok(l) => l,
        Err(err) if err.kind() == ErrorKind::PermissionDenied => return,
        Err(err) => panic!("bind loopback: {err}"),
    };
    let addr = listener.local_addr().expect("local_addr");
    let port = addr.port();
    match TcpStream::connect_timeout(&addr, Duration::from_millis(200)) {
        Ok(s) => {
            drop(s);
            let _ = listener.accept();
        }
        Err(err) if err.kind() == ErrorKind::PermissionDenied => return,
        Err(err) => panic!("probe connect: {err}"),
    }

    let expected_tok = "port-squatter-must-never-see-this-value";
    let (tx, rx) = mpsc::channel::<(String, Vec<u8>)>();
    let squatter = thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("accept");
        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
        let mut reader = BufReader::new(stream.try_clone().expect("clone"));
        let mut first_line = String::new();
        reader.read_line(&mut first_line).expect("read challenge");
        let req: Value = serde_json::from_str(&first_line).expect("challenge json");
        let id = req["id"].as_str().unwrap_or("");
        assert_eq!(id, "mcp-auth-1");
        assert_eq!(req["method"], json!("auth_challenge"));

        // Port-squatter does not know the control token and returns a forged server_proof.
        let fake_nonce = curvebook_platform::encode_hex_32(&[0x55_u8; 32]);
        let forged_proof = curvebook_platform::encode_hex_32(&[0xaa_u8; 32]);
        let reply = json!({ "id": id, "ok": true, "result": { "server_nonce": fake_nonce, "server_proof": forged_proof } });
        writeln!(stream, "{reply}").expect("write forged reply");
        stream.flush().expect("flush");

        // Read until client disconnects: must receive ZERO further bytes (no auth_response, no client_proof, no token).
        let mut trailing = Vec::new();
        let _ = reader.read_to_end(&mut trailing);
        tx.send((first_line, trailing)).expect("send capture");
    });

    let mut state = McpServerState::with_control_port(port).expect("port").with_control_token(expected_tok).expect("token");
    let err = state.send_live_control("ping", json!({})).expect_err("bad server_proof must fail");
    assert_eq!(err.code, curvebook_doc::ErrorCode::BadInput);
    assert!(err.message.contains("unauthorized") && err.message.contains("server proof mismatch"), "unexpected error: {err:?}");
    assert!(!state.has_pooled_control_connection(), "failed handshake must not pool connection");

    let (first_line, trailing) = rx.recv_timeout(Duration::from_secs(2)).expect("capture");
    squatter.join().expect("squatter thread");
    assert!(!first_line.contains(expected_tok), "initial auth_challenge must contain zero token bytes: {first_line}");
    assert!(
        trailing.is_empty(),
        "client must disconnect immediately without sending auth_response or secret bytes, got: {:?}",
        String::from_utf8_lossy(&trailing)
    );
}

#[test]
fn pooled_control_connection_reuses_socket_recycles_after_idle_drops_on_quit_and_refreshes_stale_token() {
    use std::io::{BufRead, BufReader, ErrorKind, Write};
    use std::net::{TcpListener, TcpStream};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::thread;
    use std::time::Duration;

    use super::live_control::POOL_IDLE_RECYCLE;

    let listener = match TcpListener::bind("127.0.0.1:0") {
        Ok(l) => l,
        Err(err) if err.kind() == ErrorKind::PermissionDenied => return,
        Err(err) => panic!("bind loopback: {err}"),
    };
    let addr = listener.local_addr().expect("local_addr");
    let port = addr.port();
    match TcpStream::connect_timeout(&addr, Duration::from_millis(200)) {
        Ok(s) => {
            drop(s);
            let _ = listener.accept();
        }
        Err(err) if err.kind() == ErrorKind::PermissionDenied => return,
        Err(err) => panic!("probe connect: {err}"),
    }

    let accept_count = Arc::new(AtomicUsize::new(0));
    let auth_count = Arc::new(AtomicUsize::new(0));
    let accept_c = Arc::clone(&accept_count);
    let auth_c = Arc::clone(&auth_count);

    let server = thread::spawn(move || {
        let server_auth = curvebook_platform::ControlAuth::from_token("fresh-token-000001").expect("server auth");
        let mut conn_idx = 0_usize;
        while let Ok((mut stream, _)) = listener.accept() {
            conn_idx += 1;
            accept_c.fetch_add(1, Ordering::SeqCst);
            let mut reader = BufReader::new(stream.try_clone().expect("clone"));
            let mut authed = false;
            let mut pending = None;
            loop {
                let mut line = String::new();
                let n = reader.read_line(&mut line).unwrap_or(0);
                if n == 0 {
                    break;
                }
                assert!(
                    !line.contains("fresh-token-000001") && !line.contains("stale-token-000001"),
                    "client must never transmit raw bearer token: {line}"
                );
                let req: Value = serde_json::from_str(&line).expect("req json");
                let id = req["id"].as_str().unwrap_or("").to_owned();
                let method = req["method"].as_str().unwrap_or("");
                if method == "auth_challenge" {
                    let cnonce = req["params"]["client_nonce"].as_str().unwrap_or("");
                    let (p, snonce, sproof) = server_auth.begin_server_challenge(cnonce).expect("challenge").expect("valid nonce");
                    pending = Some(p);
                    let resp = json!({ "id": id, "ok": true, "result": { "server_nonce": snonce, "server_proof": sproof } });
                    let _ = writeln!(stream, "{resp}");
                    let _ = stream.flush();
                    continue;
                }
                if method == "auth_response" {
                    auth_c.fetch_add(1, Ordering::SeqCst);
                    let cproof = req["params"]["client_proof"].as_str().unwrap_or("");
                    let ok = pending.take().is_some_and(|p| server_auth.verify_challenge_response(p, cproof));
                    if ok {
                        authed = true;
                        let resp = json!({ "id": id, "ok": true, "result": { "authenticated": true } });
                        let _ = writeln!(stream, "{resp}");
                        let _ = stream.flush();
                        continue;
                    }
                    let resp = json!({
                        "id": id,
                        "ok": false,
                        "error": "unauthorized: invalid control token",
                        "error_detail": { "code": "unauthorized", "message": "unauthorized: invalid control token" }
                    });
                    let _ = writeln!(stream, "{resp}");
                    let _ = stream.flush();
                    break;
                }
                assert!(authed, "every request on conn #{conn_idx} must arrive after upfront challenge-response handshake");
                if method == "drop.mutating" || (method == "ping" && req["params"]["drop_once"] == json!(true) && conn_idx == 5) {
                    break;
                }
                let resp = json!({ "id": id, "ok": true, "result": { "method": method, "id": id, "conn": conn_idx } });
                let _ = writeln!(stream, "{resp}");
                let _ = stream.flush();
                if method == "app.quit" || method == "test.stop" {
                    return;
                }
            }
        }
    });

    let mut state = McpServerState::with_control_port(port).expect("port");
    let resolve_calls = Arc::new(AtomicUsize::new(0));
    let resolve_c = Arc::clone(&resolve_calls);
    let mut resolver = move |_p: u16| {
        resolve_c.fetch_add(1, Ordering::SeqCst);
        Ok(Some(String::from("fresh-token-000001")))
    };

    let r1 = state.send_live_control_with_resolver("ping", json!({}), &mut resolver).expect("r1");
    let r2 = state.send_live_control_with_resolver("doc.inspect", json!({}), &mut resolver).expect("r2");
    let r3 = state.send_live_control_with_resolver("ui.state", json!({}), &mut resolver).expect("r3");
    assert_eq!((&r1["conn"], &r2["conn"], &r3["conn"]), (&json!(1), &json!(1), &json!(1)));
    assert_eq!((&r1["id"], &r2["id"], &r3["id"]), (&json!("mcp-1"), &json!("mcp-2"), &json!("mcp-3")));
    assert_eq!(resolve_calls.load(Ordering::SeqCst), 1, "default token must be cached across RPCs");
    assert_eq!(accept_count.load(Ordering::SeqCst), 1);
    assert_eq!(auth_count.load(Ordering::SeqCst), 1);
    assert!(state.has_pooled_control_connection());

    state.backdate_pooled_control_connection(POOL_IDLE_RECYCLE + Duration::from_millis(50));
    let r4 = state.send_live_control_with_resolver("ping", json!({}), &mut resolver).expect("r4");
    assert_eq!(r4["conn"], json!(2));
    assert_eq!(r4["id"], json!("mcp-1"), "recycled connection resets req sequence");

    // Stale token triggers server-proof mismatch -> disconnects without sending auth_response -> refreshes token once and succeeds.
    state.seed_cached_default_token_for_test(Some(String::from("stale-token-000001")));
    let r5 = state.send_live_control_with_resolver("ping", json!({}), &mut resolver).expect("stale token must refresh once and succeed");
    assert_eq!(r5["conn"], json!(4), "conn #3 rejected stale token, conn #4 authenticated refreshed token");
    assert_eq!(resolve_calls.load(Ordering::SeqCst), 2, "unauthorized must re-read default token exactly once");

    let mut_err = state.send_live_control_with_resolver("drop.mutating", json!({}), &mut resolver).expect_err("mutating EOF must fail");
    assert_eq!(mut_err.code, curvebook_doc::ErrorCode::IoError);
    assert!(!mut_err.retryable, "post-write failure of a mutating RPC must not be retryable: {mut_err:?}");
    assert!(mut_err.remediation.as_deref().is_some_and(|r| r.contains("may have applied")), "{mut_err:?}");
    assert!(!state.has_pooled_control_connection(), "IO error must drop pooled connection");

    let prime = state.send_live_control_with_resolver("ping", json!({}), &mut resolver).expect("prime conn #5");
    assert_eq!(prime["conn"], json!(5));
    let retried = state.send_live_control_with_resolver("ping", json!({ "drop_once": true }), &mut resolver).expect("read-only must retry");
    assert_eq!(retried["conn"], json!(6), "read-only EOF on reused conn must reconnect to conn #6");

    let quit = state.send_live_control_with_resolver("app.quit", json!({}), &mut resolver).expect("quit");
    assert_eq!(quit["method"], json!("app.quit"));
    assert!(!state.has_pooled_control_connection(), "app.quit must drop pooled connection");

    server.join().expect("server thread");
}

#[test]
fn is_readonly_ui_catalog_command_classifies_readonly_and_mutating_commands() {
    use super::live_control::is_readonly_ui_catalog_command;

    assert!(is_readonly_ui_catalog_command("ui.screenshot"));
    assert!(is_readonly_ui_catalog_command("ui.result.applyRemediation"));
    assert!(is_readonly_ui_catalog_command("ui.result.inspectDiagnostics"));
    assert!(!is_readonly_ui_catalog_command("file.new"));
    assert!(!is_readonly_ui_catalog_command("edit.undo"));
    assert!(!is_readonly_ui_catalog_command("unknown.command"));
}

fn assert_registered_engine_ids(ui_id: &str, ids: &[&str]) {
    use std::collections::BTreeSet;

    let reg = curvebook_engine::cmd::registry();
    assert!(!ids.is_empty(), "`{ui_id}` declares headless engine reach with no engine command IDs");
    let mut seen = BTreeSet::new();
    for &engine_id in ids {
        assert!(seen.insert(engine_id), "`{ui_id}` lists duplicate engine command `{engine_id}`");
        assert!(reg.get(engine_id).is_some(), "`{ui_id}` references unregistered engine command `{engine_id}`");
    }
}

#[test]
fn ui_commands_headless_reach_references_registered_engine_commands() {
    use crate::ui_catalog::HeadlessReach;

    let (mut engine_backed, mut needs_window, mut needs_os) = (0usize, 0usize, 0usize);

    for spec in UI_COMMANDS {
        match spec.headless {
            HeadlessReach::Engine(ids) => {
                engine_backed += 1;
                assert_eq!(spec.headless.status(), "yes");
                assert_eq!(spec.headless.no_reason(), None);
                assert_registered_engine_ids(spec.id, ids);
            }
            HeadlessReach::Partial(ids) => {
                assert_eq!(spec.headless.status(), "partial");
                assert_eq!(spec.headless.no_reason(), None);
                assert_registered_engine_ids(spec.id, ids);
            }
            HeadlessReach::NeedsWindow => {
                needs_window += 1;
                assert_eq!(spec.headless.status(), "no");
                assert_eq!(spec.headless.no_reason(), Some("needs_window"));
                assert!(spec.headless.engine_commands().is_empty());
            }
            HeadlessReach::NeedsOsService => {
                needs_os += 1;
                assert_eq!(spec.headless.status(), "no");
                assert_eq!(spec.headless.no_reason(), Some("needs_os_service"));
                assert!(spec.headless.engine_commands().is_empty());
            }
            HeadlessReach::EngineGap => {
                assert_eq!(spec.headless.status(), "no");
                assert_eq!(spec.headless.no_reason(), Some("engine_gap"));
                assert!(spec.headless.engine_commands().is_empty());
            }
        }
    }

    assert!(engine_backed > 0 && needs_window > 0 && needs_os > 0);
}

#[test]
fn command_list_full_detail_surfaces_headless_reach_metadata() {
    let mut state = McpServerState::new();
    let res = call_tool(&mut state, "command_list", json!({ "ui_only": true, "detail": "full" })).expect("command_list full");
    assert!(!res.is_error);
    let parsed = res.structured_content.expect("structured_content");
    let list = parsed["commands"].as_array().expect("commands array");
    assert_eq!(list.len(), UI_COMMANDS.len());

    for spec in UI_COMMANDS {
        let entry = list.iter().find(|c| c["id"] == spec.id).expect("ui entry");
        assert_eq!(entry["headless"], json!(spec.headless.status()));
        if let Some(reason) = spec.headless.no_reason() {
            assert_eq!(entry["headless_reason"], json!(reason));
            assert!(entry.get("engine_commands").is_none());
        } else {
            assert!(entry.get("headless_reason").is_none());
            assert_eq!(entry["engine_commands"], json!(spec.headless.engine_commands()));
        }
    }
}

#[test]
fn ok_json_enforces_default_wire_budget_and_returns_structured_resource_limit_error() {
    use super::{MAX_TOOL_RESULT_WIRE_BYTES, ToolCallResult, serialized_json_len_bounded};

    // Small payload succeeds normally.
    let small = ToolCallResult::ok_json(&json!({ "ok": true })).expect("small ok_json");
    assert!(!small.is_error);
    assert_eq!(small.structured_content, Some(json!({ "ok": true })));

    // Oversized payload (double-serialized in `content[0].text` + `structuredContent` > MAX_TOOL_RESULT_WIRE_BYTES)
    // returns a structured `resource_limit` error result that fits within the wire budget.
    let oversized = json!({ "blob": "x".repeat(MAX_TOOL_RESULT_WIRE_BYTES / 2) });
    let res = ToolCallResult::ok_json(&oversized).expect("oversized ok_json returns structured error");
    assert!(res.is_error, "oversized ok_json must set is_error = true");
    let sc = res.structured_content.as_ref().and_then(Value::as_object).expect("structured error content");
    assert_eq!(sc.get("code"), Some(&json!("resource_limit")));
    assert_eq!(sc.get("details").and_then(|d| d.get("max_wire_bytes")), Some(&json!(MAX_TOOL_RESULT_WIRE_BYTES)));
    assert!(sc.get("remediation").and_then(Value::as_str).is_some_and(|r| !r.is_empty()), "resource_limit error must include actionable remediation");
    assert!(
        serialized_json_len_bounded(&res, MAX_TOOL_RESULT_WIRE_BYTES).is_some(),
        "returned structured error must fit within MAX_TOOL_RESULT_WIRE_BYTES"
    );
}

#[test]
fn control_token_file_uses_platform_4096_limit_and_control_auth_validation() {
    let tmp_dir = std::env::temp_dir().join(format!("cb-mcp-tok-4096-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).expect("create temp dir");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp_dir, std::fs::Permissions::from_mode(0o700)).expect("chmod 0700");
    }
    let port = 49_876_u16;
    let fake_env = |key: &str| -> Option<std::ffi::OsString> {
        match key {
            "HOME" | "USERPROFILE" | "APPDATA" | "XDG_CONFIG_HOME" => Some(tmp_dir.as_os_str().to_os_string()),
            _ => None,
        }
    };
    let tok_path = super::live_control::control_token_file_path_with_env(port, &fake_env).expect("token path");
    // 2048-byte file (between legacy 1024 and platform 4096 limit) with valid trimmed token succeeds.
    let mut padded = b"valid-token-4096".to_vec();
    padded.resize(2048, b'\n');
    curvebook_platform::private_fs::write_private_secret_file(&tok_path, &padded).expect("write 2048B token file");
    assert_eq!(
        super::live_control::resolve_default_control_token_with_env(port, &fake_env).expect("accept 2048B token file"),
        Some(String::from("valid-token-4096"))
    );

    // > MAX_CONTROL_TOKEN_FILE_BYTES (4096) rejected.
    let mut oversized = b"valid-token-4096".to_vec();
    oversized.resize(curvebook_platform::private_fs::MAX_CONTROL_TOKEN_FILE_BYTES + 1, b'\n');
    curvebook_platform::private_fs::write_private_secret_file(&tok_path, &oversized).expect("write oversized token file");
    assert!(super::live_control::resolve_default_control_token_with_env(port, &fake_env).is_err());

    let _ = std::fs::remove_dir_all(&tmp_dir);
}
