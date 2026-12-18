use std::path::Path;

use curvebook_doc::ErrorCode;
use curvebook_format::ImportOptions;
use curvebook_render::TiffCompression;
use serde_json::json;

use super::export::{format_inline_export_result, validate_inline_uncompressed_tiff_dimensions};
use super::open::build_live_report_import_params;
use super::{MAX_INLINE_EXPORT_BYTES, MAX_LIVE_INLINE_ARCHIVE_BYTES};

#[test]
fn live_report_import_prefers_path_and_rejects_oversized_inline_fallback_before_base64() {
    let opts = ImportOptions::default();
    let by_path =
        build_live_report_import_params(Some(Path::new("/study/big.pzfx")), Some(b"ignored"), "pzfx", &opts, true).expect("path-based import params");
    assert_eq!(by_path, json!({ "path": "/study/big.pzfx", "merge": true }));

    let small_inline = build_live_report_import_params(None, Some(b"PK\x03\x04"), "xlsx", &opts, false).expect("small inline fallback");
    assert_eq!(small_inline, json!({ "bytes_base64": "UEsDBA==", "merge": false }));

    let oversized = vec![0x55_u8; MAX_LIVE_INLINE_ARCHIVE_BYTES + 1];
    let err = build_live_report_import_params(None, Some(&oversized), "xlsx", &opts, false).expect_err("oversized inline fallback must fail");
    assert_eq!(err.code, ErrorCode::ResourceLimit);
}

#[test]
fn attach_xlsx_command_params_forwards_r17_7_options() {
    use curvebook_doc::ColumnEqualsFilter;
    use curvebook_format::XlsxImportOptions;

    let xopts = XlsxImportOptions {
        cell_range: Some(String::from("B4:M11")),
        skip_rows: 3,
        fill_merged_cells: true,
        split_by_column: Some(0),
        row_match: Some(ColumnEqualsFilter { column: 1, equals: String::from("ChA"), drop_column: false }),
        extract_preamble_info: true,
        ..XlsxImportOptions::default()
    };
    let opts = ImportOptions { xlsx: Some(xopts), ..ImportOptions::default() };
    let params = build_live_report_import_params(Some(Path::new("/study/kinetic.xlsx")), None, "xlsx", &opts, true).expect("live xlsx params");
    assert_eq!(params["cell_range"], "B4:M11");
    assert_eq!(params["skip_rows"], 3);
    assert_eq!(params["fill_merged_cells"], true);
    assert_eq!(params["split_by_column"], 0);
    assert_eq!(params["row_match"], json!({ "column": 1, "equals": "ChA", "drop_column": false }));
    assert_eq!(params["extract_preamble_info"], true);
}

#[test]
fn format_inline_export_result_rejects_oversized_payload_before_base64() {
    let oversized = vec![0x41_u8; MAX_INLINE_EXPORT_BYTES + 1];
    for fmt in ["tiff", "png", "svg"] {
        let res = format_inline_export_result(fmt, "g1", &oversized, None).expect("structured error result");
        assert!(res.is_error, "{fmt} payload above MAX_INLINE_EXPORT_BYTES must return isError");
        let sc = res.structured_content.as_ref().expect("structured_content");
        assert_eq!(sc["code"], "resource_limit");
        assert!(sc["remediation"].as_str().is_some_and(|r| r.contains("output_path")), "remediation for {fmt} should mention output_path: {sc}");
    }
}

#[test]
fn validate_inline_uncompressed_tiff_dimensions_enforces_bpp_budget() {
    let err = validate_inline_uncompressed_tiff_dimensions(Some(8192), Some(8192), TiffCompression::None, false, false)
        .expect_err("8192x8192 RGB uncompressed TIFF must be rejected");
    assert_eq!(err.code, ErrorCode::ResourceLimit);
    assert!(err.remediation.as_deref().is_some_and(|r| r.contains("output_path")));

    // 2048x1024 RGBA (4 bpp) = 8 MiB > 6 MiB -> rejected; same dimensions grayscale (1 bpp) = 2 MiB -> allowed.
    assert!(validate_inline_uncompressed_tiff_dimensions(Some(2048), Some(1024), TiffCompression::None, true, false).is_err());
    assert!(validate_inline_uncompressed_tiff_dimensions(Some(2048), Some(1024), TiffCompression::None, false, true).is_ok());
    // LZW-compressed TIFF is not pre-rejected by the uncompressed pixel-byte estimate.
    assert!(validate_inline_uncompressed_tiff_dimensions(Some(8192), Some(8192), TiffCompression::Lzw, false, false).is_ok());
}

#[test]
fn sanitize_command_params_enforces_parity_on_all_extra_path_keys() {
    use curvebook_engine::{ExternalPathPolicy, Session};

    use super::sanitize_command_params;
    use crate::McpServerState;

    let dir = std::env::temp_dir().join(format!("cb-mcp-path-parity-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);

    let mut workdir_state = McpServerState::new();
    workdir_state.set_workdir(Some(&dir)).expect("set workdir");
    let reject_state = McpServerState::from_session(Session::new().with_path_policy(ExternalPathPolicy::RejectExternal));

    for key in ["dir", "directory", "destination_path", "destinationPath", "unpacked_dir", "unpackedDir", "output_path", "outputPath"] {
        let mut empty = json!({ key: "   " });
        let err = sanitize_command_params(&workdir_state, &mut empty).expect_err("empty path must fail under Workdir");
        assert_eq!(err.code, ErrorCode::BadInput, "key `{key}`");

        let mut non_str = json!({ key: 99 });
        let err = sanitize_command_params(&workdir_state, &mut non_str).expect_err("non-string path must fail under Workdir");
        assert_eq!(err.code, ErrorCode::BadInput, "key `{key}`");

        let mut escape = json!({ key: "../outside.csv" });
        let err = sanitize_command_params(&workdir_state, &mut escape).expect_err("escape must fail under Workdir");
        assert_eq!(err.code, ErrorCode::PathEscape, "key `{key}`");

        let mut rej = json!({ key: "inside.csv" });
        let err = sanitize_command_params(&reject_state, &mut rej).expect_err("path must fail under RejectExternal");
        assert_eq!(err.code, ErrorCode::PathEscape, "key `{key}`");
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn split_roots_confine_mcp_reads_and_writes_independently() {
    use super::{resolve_mcp_read_path, resolve_mcp_write_path, sanitize_command_params};
    use crate::McpServerState;

    let base = std::env::temp_dir().join(format!("cb-mcp-split-roots-{}", std::process::id()));
    let read_dir = base.join("raw");
    let write_dir = base.join("out");
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&read_dir).unwrap();
    std::fs::create_dir_all(&write_dir).unwrap();

    let state = McpServerState::with_split_roots(std::slice::from_ref(&read_dir), std::slice::from_ref(&write_dir)).expect("split roots");

    let in_read = read_dir.join("data.csv");
    let in_write = write_dir.join("result.svg");

    assert!(resolve_mcp_read_path(&state, &in_read.to_string_lossy()).is_ok());
    assert_eq!(resolve_mcp_write_path(&state, &in_read.to_string_lossy()).unwrap_err().code, ErrorCode::PathEscape);

    assert!(resolve_mcp_write_path(&state, &in_write.to_string_lossy()).is_ok());
    assert_eq!(resolve_mcp_read_path(&state, &in_write.to_string_lossy()).unwrap_err().code, ErrorCode::PathEscape);

    let mut bad_write_param = json!({ "output_path": in_read.to_string_lossy() });
    assert_eq!(sanitize_command_params(&state, &mut bad_write_param).unwrap_err().code, ErrorCode::PathEscape);

    let mut good_write_param = json!({ "output_path": in_write.to_string_lossy() });
    assert!(sanitize_command_params(&state, &mut good_write_param).is_ok());

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn sanitize_command_params_rejects_escaped_paths_in_nested_arrays() {
    use curvebook_engine::{ExternalPathPolicy, Session};

    use super::sanitize_command_params;
    use crate::McpServerState;

    let dir = std::env::temp_dir().join(format!("cb-mcp-nested-array-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);

    let mut workdir_state = McpServerState::new();
    workdir_state.set_workdir(Some(&dir)).expect("set workdir");
    let reject_state = McpServerState::from_session(Session::new().with_path_policy(ExternalPathPolicy::RejectExternal));

    let mut nested_escape = json!({
        "steps": [
            { "op": "noop" },
            [ { "output_path": "../escaped.csv" } ]
        ]
    });
    let err = sanitize_command_params(&workdir_state, &mut nested_escape).expect_err("escaped path inside nested array must fail under Workdir");
    assert_eq!(err.code, ErrorCode::PathEscape);

    let mut nested_reject = json!({
        "steps": [ { "output_path": "inside.csv" } ]
    });
    let err = sanitize_command_params(&reject_state, &mut nested_reject).expect_err("path inside array must fail under RejectExternal");
    assert_eq!(err.code, ErrorCode::PathEscape);

    let mut nested_ok = json!({
        "steps": [
            { "op": "noop" },
            [ { "output_path": "safe_out.csv" } ]
        ]
    });
    assert!(sanitize_command_params(&workdir_state, &mut nested_ok).is_ok());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn format_inline_export_result_encodes_tiff_with_raster_metadata() {
    use curvebook_engine::services::RasterMetadata;

    let payload = b"II*\x00";
    let res = format_inline_export_result("tiff", "graph-1", payload, Some(RasterMetadata { width_px: 320, height_px: 240, dpi: 300 }))
        .expect("inline tiff export");
    assert!(!res.is_error);
    let sc = res.structured_content.as_ref().expect("structured_content");
    assert_eq!(sc["format"], "tiff");
    assert_eq!(sc["sheet_id"], "graph-1");
    assert_eq!(sc["encoding"], "base64");
    assert_eq!(sc["width_px"], 320);
    assert_eq!(sc["height_px"], 240);
    assert_eq!(sc["dpi"], 300);
    assert_eq!(sc["bytes_len"], 4);
    assert_eq!(sc["data"], "SUkqAA==");

    let default_meta = format_inline_export_result("tiff", "graph-1", payload, None).expect("inline tiff without meta");
    assert!(!default_meta.is_error);
    let sc_default = default_meta.structured_content.as_ref().expect("structured_content");
    assert_eq!(sc_default["width_px"], 0);
    assert_eq!(sc_default["height_px"], 0);
}

#[test]
fn handle_export_live_attach_inline_preserves_raster_dimensions_and_dpi() {
    use crate::{McpServerState, call_tool};

    let mut state = McpServerState::with_control_port(49388).expect("control port").with_control_handler(|method, _params| {
        assert_eq!(method, "doc.export");
        Ok(json!({
            "sheet_id": "graph-1",
            "data_base64": "iVBORw==",
            "width_px": 640,
            "height_px": 480,
            "dpi": 300,
        }))
    });

    let res = call_tool(&mut state, "export", json!({ "format": "png", "sheet_id": "graph-1" })).expect("live inline png export");
    assert!(!res.is_error, "expected ok live inline export: {:?}", res.structured_content);
    let sc = res.structured_content.as_ref().expect("structured_content");
    assert_eq!(sc["format"], "png");
    assert_eq!(sc["sheet_id"], "graph-1");
    assert_eq!(sc["width_px"], 640);
    assert_eq!(sc["height_px"], 480);
    assert_eq!(sc["dpi"], 300);
    assert_eq!(sc["bytes_len"], 4);
}
