//! Verify `docs/commands.md` matches `curvebook_engine::cmd::render_commands_markdown()`.
#![forbid(unsafe_code)]

use std::fs;
use std::path::Path;

use curvebook_engine::cmd::{self, registry, render_commands_markdown};

fn normalize_newlines(s: &str) -> String {
    s.replace("\r\n", "\n")
}

#[test]
fn docs_commands_md_matches_engine_registry() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().and_then(Path::parent).expect("workspace root");
    let doc_path = root.join("docs/commands.md");
    let existing = std::fs::read_to_string(&doc_path).expect("read docs/commands.md");
    let expected = render_commands_markdown();
    assert_eq!(
        normalize_newlines(&existing),
        normalize_newlines(&expected),
        "docs/commands.md is out of sync with curvebook_engine::cmd; run `cargo xtask commands`"
    );
    assert!(expected.contains(&format!("Registered commands: {}", registry().len())));
}

fn extract_fn_body<'a>(src: &'a str, fn_sig: &str) -> Result<&'a str, String> {
    let start = src.find(fn_sig).ok_or_else(|| format!("missing function `{fn_sig}`"))?;
    let open = src.get(start..).and_then(|tail| tail.find('{')).map(|i| start + i).ok_or_else(|| format!("missing `{{` for `{fn_sig}`"))?;
    let bytes = src.as_bytes();
    let (mut i, mut depth) = (open, 0usize);
    while i < bytes.len() {
        if bytes.get(i..i + 2) == Some(b"//") {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if bytes[i] == b'"' {
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' {
                    i += 2;
                    continue;
                }
                if bytes[i] == b'"' {
                    i += 1;
                    break;
                }
                i += 1;
            }
            continue;
        }
        match bytes[i] {
            b'{' => depth += 1,
            b'}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return src.get(open..=i).ok_or_else(|| format!("invalid UTF-8 boundary for `{fn_sig}`"));
                }
            }
            _ => {}
        }
        i += 1;
    }
    Err(format!("unclosed function body for `{fn_sig}`"))
}

fn extract_quoted_literals(body: &str) -> Vec<String> {
    let bytes = body.as_bytes();
    let (mut i, mut out) = (0usize, Vec::new());
    while i < bytes.len() {
        if bytes.get(i..i + 2) == Some(b"//") {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if bytes[i] == b'"' {
            let start = i + 1;
            i = start;
            while i < bytes.len() {
                if bytes[i] == b'\\' {
                    i += 2;
                    continue;
                }
                if bytes[i] == b'"' {
                    if let Some(lit) = body.get(start..i) {
                        out.push(lit.to_owned());
                    }
                    i += 1;
                    break;
                }
                i += 1;
            }
            continue;
        }
        i += 1;
    }
    out
}

#[test]
fn ui_and_mcp_command_id_literals_exist_in_registry() -> Result<(), String> {
    let ws_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .ok_or_else(|| String::from("failed to resolve workspace root from CARGO_MANIFEST_DIR"))?;
    let registry = cmd::registry();

    for (rel_path, fn_sig) in [
        ("crates/mcp/src/protocol/tasks.rs", "fn is_task_eligible_command_id("),
        ("crates/ui-egui/src/egui_shell/intents/executors.rs", "fn created_sheet_id_from_outcome("),
    ] {
        let src = fs::read_to_string(ws_root.join(rel_path)).map_err(|e| format!("failed to read {rel_path}: {e}"))?;
        let body = extract_fn_body(&src, fn_sig)?;
        let dotted: Vec<String> = extract_quoted_literals(body).into_iter().filter(|lit| lit.contains('.')).collect();
        assert!(!dotted.is_empty(), "expected at least one command-ID literal in {rel_path}::{fn_sig}");
        for lit in dotted {
            if lit.ends_with('.') {
                assert!(
                    registry.specs().any(|spec| spec.id.starts_with(lit.as_str())),
                    "{rel_path} ({fn_sig}) references unknown command-ID prefix `{lit}`"
                );
            } else {
                assert!(registry.get(&lit).is_some(), "{rel_path} ({fn_sig}) references nonexistent engine command ID `{lit}`");
            }
        }
    }
    Ok(())
}
