//! Rust source-literal scanner and MCP JSON-RPC / window-title brand scanners.

use std::borrow::Cow;

use crate::rust_lex::{ExtractedLiteral, RustLexer};
use crate::scan_util::{norm_rel, words_has};

use super::markup_pdf::decode_base64_for_data_uri;
use super::{
    ADAPTED_WORDS, BRAND_WORDS, BrandHit, INTEROP_CORPUS_ALLOWLIST_FILE, INTEROP_CORPUS_DEFAULT_DIR, PRISM_EXPORT_ALLOWLIST_FILE,
    PRISM_MIN_VERSION_KEY, PZFX_EXPORT_ALLOWLIST_FILE, PZFX_VENDOR_ROOT_ELEMENT, PrismPolicy, SUITE_WORDS, TokenScratch, check_png_metadata_checked,
    check_single_string_with_extra, check_svg_metadata, emit_words, is_crates_or_apps_path, is_import_export_prism_literal,
    is_prism_format_module_path,
};

fn is_negative_brand_guard_literal(path: &str, src: &str, lit: &ExtractedLiteral) -> bool {
    if !(path.starts_with("tests/") || path.contains("/tests/")) || lit.start_line != lit.end_line {
        return false;
    }
    let ls = src.get(..lit.quote_start).and_then(|s| s.rfind('\n')).map_or(0, |p| p + 1);
    let le = src.get(lit.quote_end..).and_then(|s| s.find('\n')).map_or(src.len(), |r| lit.quote_end + r);
    let blanked = crate::rust_lex::blank_comments_and_literals(src.get(ls..le).unwrap_or(""));
    blanked
        .get(..lit.quote_start.saturating_sub(ls))
        .unwrap_or("")
        .rsplit_once("for forbidden in [")
        .is_some_and(|(_, tail)| !tail.contains(']') && blanked.get(lit.quote_end.saturating_sub(ls)..).unwrap_or("").contains(']'))
}

fn static_mcp_catalog_tool_name(src: &str, quote_start: usize) -> Option<&str> {
    let prefix = src.get(..quote_start)?;
    if !prefix.trim_end().ends_with("input_schema: parse_static_schema(") {
        return None;
    }
    let marker = "name: String::from(\"";
    let (_, after) = prefix.rsplit_once(marker)?;
    let (name, _) = after.split_once('"')?;
    Some(name)
}

pub(super) fn scan_rust(path: &str, text: &str, out: &mut Vec<BrandHit>) {
    const FMT_TOKS: &str = "table.importPrism importPrism import_prism_bytes project.exportPrism exportPrism export_prism_bytes project_export_prism ExportPrismParams run_project_export_prism <PrismFile </PrismFile> PrismXMLVersion PrismTableMeta";
    let (lines, mut lexer, mut scratch) = (text.lines().collect::<Vec<_>>(), RustLexer::new(text), TokenScratch::default());
    let (strict_ui, is_fmt) = (
        path.starts_with("crates/ui-egui/src/") || path.starts_with("crates/ui-state/src/") || path.starts_with("apps/"),
        ["crates/format/", "crates/format-pzfx/", "crates/format-archive/", "crates/engine/", "crates/mcp/", "apps/"]
            .iter()
            .any(|p| path.starts_with(p)),
    );
    while !lexer.is_eof() {
        if let Some((start_line, body)) = lexer.try_read_comment() {
            let allow_it = path == "crates/stats/src/pvalue_stack.rs" && body.contains("Teoria statistica delle classi");
            for (off, line_text) in body.lines().enumerate() {
                let mut work = Cow::Borrowed(line_text);
                if is_fmt {
                    for tok in FMT_TOKS.split_ascii_whitespace() {
                        if work.contains(tok) {
                            work = Cow::Owned(work.replace(tok, "format_tok"));
                        }
                    }
                    if (work.contains("`pzfx`") || work.contains("`curvebook`")) && work.contains("`prism`") {
                        work = Cow::Owned(work.replace("`prism`", "`fmt`"));
                    }
                }
                emit_words(path, &work, &BRAND_WORDS, PrismPolicy::RustComment(allow_it), |_| start_line + off, &mut scratch, out);
            }
        } else if lexer.try_skip_char_literal() {
        } else if let Some(lit) = lexer.try_read_raw_string().or_else(|| lexer.try_read_quoted_string()) {
            let rel_path = norm_rel(path);
            if rel_path == "crates/mcp/src/tools/catalog.rs"
                && lit.text.trim_start().starts_with('{')
                && let Some(entry_tool) = static_mcp_catalog_tool_name(text, lit.quote_start)
                && let Ok(val) = serde_json::from_str::<serde_json::Value>(&lit.text)
            {
                let ctx = McpScanCtx { source: path, method: "tools/list", called_tool: None, entry_tool: Some(entry_tool) };
                scan_mcp_json_value(ctx, "/result/tools/0/inputSchema", &val, out);
                continue;
            }
            if is_negative_brand_guard_literal(path, text, &lit)
                || (rel_path == INTEROP_CORPUS_ALLOWLIST_FILE && lit.text == INTEROP_CORPUS_DEFAULT_DIR)
                || (rel_path == PZFX_EXPORT_ALLOWLIST_FILE && lit.text == PZFX_VENDOR_ROOT_ELEMENT)
                || (rel_path == PRISM_EXPORT_ALLOWLIST_FILE && lit.text == PRISM_MIN_VERSION_KEY)
            {
                continue;
            }
            let pol = PrismPolicy::RustLiteral {
                bare: is_import_export_prism_literal(path, text, &lit),
                cmd: lit.text.contains("table.importPrism")
                    || lit.text == "cmd.table.importPrism"
                    || lit.text == "importPrism"
                    || lit.text.contains("project.exportPrism")
                    || lit.text == "cmd.project.exportPrism"
                    || lit.text == "exportPrism",
                xml: ["<PrismFile", "</PrismFile>", "PrismXMLVersion"].iter().any(|t| lit.text.contains(t)) || lit.text.trim() == "PrismFile",
                it_stat: (path.starts_with("crates/i18n/src/") || (strict_ui && path == "crates/ui-egui/src/i18n.rs"))
                    && lines.get(lit.start_line.saturating_sub(1)).is_some_and(|l| l.trim_start().starts_with("it:")),
                test_op: is_format_test_container_literal(path, &lit.text),
            };
            let line_of = |pos: usize| lit.byte_lines.get(pos).copied().unwrap_or(lit.start_line);
            emit_words(path, &lit.text, &BRAND_WORDS, pol, line_of, &mut scratch, out);
            emit_words(path, &lit.text, &SUITE_WORDS, PrismPolicy::Strict, line_of, &mut scratch, out);
            if is_crates_or_apps_path(path) {
                emit_words(path, &lit.text, &ADAPTED_WORDS, PrismPolicy::Strict, line_of, &mut scratch, out);
            }
        } else if let Some((line, ident)) = lexer.try_read_identifier() {
            let pol = PrismPolicy::RustIdent {
                dsl_jmp: path == "crates/fit/src/dsl.rs" && ident == "jmp_end",
                canonical_prism: is_canonical_format_rust_ident(path, ident),
            };
            emit_words(path, ident, &BRAND_WORDS, pol, |_| line, &mut scratch, out);
        } else {
            lexer.advance_one();
        }
    }
}

fn is_format_test_container_literal(path: &str, text: &str) -> bool {
    const WORDS: &str = "zip|pzfx|bytes|open |open:|write |save |to prism|finish |import |export |expected |prism json|prism:|batch schema missing";
    let is_test = path.starts_with("tests/") || path.contains("/tests/");
    ((text.contains("import_prism_bytes") || text.contains("export_prism_bytes"))
        && (path.starts_with("crates/format/") || path.starts_with("crates/format-archive/") || is_test))
        || ((is_test || is_prism_format_module_path(path))
            && !text.contains("Prism")
            && text.contains("prism")
            && text.chars().all(|b| b.is_ascii_alphanumeric() || matches!(b, '_' | '-' | '.' | '/' | ' ' | ':' | '{' | '}' | '`' | '?'))
            && WORDS.split('|').any(|w| text.contains(w)))
}

fn is_canonical_format_rust_ident(path: &str, ident: &str) -> bool {
    const EXACT: &str = "prism DESC_PRISM PrismAdapter PrismManifest PrismTableMeta PrismInfoMeta ImportPrismParams ExportPrismParams TableImportPrism ProjectExportPrism PrismFile PrismXMLVersion";
    const PFX: &str = "import_prism export_prism project_export_prism open_prism run_import_prism run_project_export_prism schema_import_prism schema_export_prism schema_project_export_prism parse_prism_constant";
    const FORBIDDEN: &str = "style theme palette logo icon ui widget dialog like clone copy competitor vendor brand title_bar";
    const REQUIRED: &str = "zip pzfx bytes import export open report manifest file path sess host res sum opened inspect container archive cleanroom synthetic merge budget json csv bad nan legacy renamed tpl batch huge test c_prism";
    if path.starts_with("crates/ui-egui/src/")
        || path.starts_with("crates/ui-state/src/")
        || (!["crates/format/", "crates/format-pzfx/", "crates/format-archive/", "crates/engine/", "crates/mcp/", "apps/"]
            .iter()
            .any(|p| path.starts_with(p))
            && !path.starts_with("tools/interop-corpus/"))
    {
        return false;
    }
    if words_has(EXACT, ident) {
        return true;
    }
    if ident.bytes().any(|b| b.is_ascii_uppercase()) {
        return false;
    }
    let toks: Vec<&str> = ident.split('_').filter(|t| !t.is_empty()).collect();
    if toks.iter().any(|t| words_has(FORBIDDEN, t)) {
        return false;
    }
    PFX.split_ascii_whitespace().any(|p| ident.starts_with(p))
        || ident == "c_prism"
        || ((path.starts_with("crates/format/tests/") || path.starts_with("crates/format-archive/tests/")) && ident.starts_with("prism_"))
        || toks.iter().any(|t| words_has(REQUIRED, t))
}

#[must_use]
pub fn check_window_title(source: &str, title: &str) -> Vec<BrandHit> {
    let mut out = Vec::new();
    check_single_string_with_extra(source, 1, title, PrismPolicy::Strict, false, &mut out);
    out
}

#[derive(Clone, Copy)]
pub(super) struct McpScanCtx<'a> {
    pub(super) source: &'a str,
    pub(super) method: &'a str,
    pub(super) called_tool: Option<&'a str>,
    pub(super) entry_tool: Option<&'a str>,
}

#[must_use]
pub fn check_mcp_rpc_response(source: &str, method: &str, called_tool: Option<&str>, response: &serde_json::Value) -> Vec<BrandHit> {
    let mut out = Vec::new();
    scan_mcp_json_value(McpScanCtx { source, method, called_tool, entry_tool: None }, "", response, &mut out);
    out
}

pub(super) fn scan_mcp_json_value(ctx: McpScanCtx<'_>, ptr: &str, val: &serde_json::Value, out: &mut Vec<BrandHit>) {
    match val {
        serde_json::Value::Object(map) => {
            let src = format!("{}:{ptr}", ctx.source);
            // PNG payloads are verified by decoding their chunks, never scanned as base64 text: a
            // `tools/call` image block (`data`, whole block skipped) or a `resources/read` `blob`.
            let is_png_mime = map.get("mimeType").and_then(serde_json::Value::as_str) == Some("image/png");
            let is_png = ctx.method == "tools/call" && is_png_mime && map.get("type").and_then(serde_json::Value::as_str) == Some("image");
            let png_field =
                if is_png { Some("data") } else { (ctx.method == "resources/read" && is_png_mime && map.contains_key("blob")).then_some("blob") };
            let next_tool = (ctx.method == "tools/list" && ptr.starts_with("/result/tools/") && ctx.entry_tool.is_none())
                .then(|| map.get("name").and_then(serde_json::Value::as_str))
                .flatten()
                .or(ctx.entry_tool);
            let child = McpScanCtx { entry_tool: next_tool, ..ctx };
            for (i, (k, v)) in map.iter().enumerate() {
                check_single_string_with_extra(&src, i + 1, k, PrismPolicy::Strict, true, out);
                if !is_png && png_field != Some(k.as_str()) {
                    scan_mcp_json_value(child, &format!("{ptr}/{k}"), v, out);
                }
            }
            if let Some(field) = png_field
                && let Some(b64) = map.get(field).and_then(serde_json::Value::as_str)
            {
                let png_src = format!("{src}/{field}#png");
                let ok = decode_base64_for_data_uri(b64).is_some_and(|raw| match check_png_metadata_checked(&png_src, &raw) {
                    Ok(hits) => {
                        out.extend(hits);
                        true
                    }
                    Err(_) => false,
                });
                if !ok {
                    out.push(BrandHit { path: png_src, line: 1, brand: "prism" });
                }
            }
        }
        serde_json::Value::Array(items) => items.iter().enumerate().for_each(|(i, x)| scan_mcp_json_value(ctx, &format!("{ptr}/{i}"), x, out)),
        serde_json::Value::String(s) => scan_mcp_leaf_string(ctx, ptr, s, out),
        _ => {}
    }
}

fn scan_mcp_leaf_string(ctx: McpScanCtx<'_>, ptr: &str, text: &str, out: &mut Vec<BrandHit>) {
    if matches!(ctx.method, "tools/call" | "resources/read") && ptr.ends_with("/text") {
        if text.trim_start().starts_with(['{', '['])
            && let Ok(inner) = serde_json::from_str::<serde_json::Value>(text)
        {
            return scan_mcp_json_value(ctx, &format!("{ptr}#json"), &inner, out);
        }
        if matches!(ctx.called_tool, Some("export_file" | "export")) && text.contains("<svg") {
            return out.extend(check_svg_metadata(&format!("{}:{ptr}#svg", ctx.source), text));
        }
    }
    let top_field = |f: &str| {
        ptr.strip_prefix("/result/tools/")
            .and_then(|r| r.split_once('/'))
            .is_some_and(|(i, t)| !i.is_empty() && i.bytes().all(|b| b.is_ascii_digit()) && t == f)
    };
    if matches!(text, "table_import_prism" | "project_export_prism")
        && ((ctx.method == "tools/list" && ctx.entry_tool == Some(text) && top_field("name"))
            || (ctx.method == "tools/call"
                && matches!(ctx.called_tool, Some("list_toolsets" | "list_commands" | "command_list"))
                && (ptr.ends_with("/name") || ptr.ends_with("/mcp_tool"))))
    {
        return;
    }
    let pol = if ctx.method == "tools/list"
        && matches!(ctx.entry_tool, Some("open_file" | "save_file" | "export_file" | "export"))
        && ptr.contains("/inputSchema/properties/format/enum/")
        && text == "prism"
    {
        PrismPolicy::AllowExactBarePrism
    } else if (ctx.method == "tools/list"
        && matches!(ctx.entry_tool, Some("table_import_prism" | "project_export_prism"))
        && top_field("description"))
        || (ctx.method == "tools/call"
            && matches!(ctx.called_tool, Some("list_toolsets" | "list_commands" | "command_list" | "ui_inspect"))
            && (ptr.ends_with("/command_id") || ptr.ends_with("/id") || ptr.ends_with("/widget_id"))
            && (matches!(text, "table.importPrism" | "project.exportPrism")
                || text.ends_with(".table.importPrism")
                || text.ends_with(".project.exportPrism")))
    {
        PrismPolicy::UiTextRun { it_stat: false, cmd_id: true }
    } else {
        PrismPolicy::Strict
    };
    check_single_string_with_extra(&format!("{}:{ptr}", ctx.source), 1, text, pol, true, out);
}
