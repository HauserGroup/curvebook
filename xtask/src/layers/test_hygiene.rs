//! Focused test and module-graph hygiene checks wired into `cargo xtask layers`:
//! - `ignore-without-reason`: reject bare `#[ignore]` without `= "reason"`.
//! - `path-format`: reject `format!("{}/...", ...display())` in non-unix-only test/platform code.
//! - `unreached-rs`: reject orphaned `.rs` files under `crates/*/src/` and `apps/*/src/`.

use std::collections::{BTreeSet, HashSet, VecDeque};
use std::path::Path;

#[cfg(test)]
use super::sort_dedup_hygiene;
use super::{HygieneViolation, WorkspaceRsCache, push_hyg};
use crate::rust_lex::{
    CfgTestSubmoduleCache, RustLexer, count_newlines, find_matching_delim, for_each_cfg_test_item, is_ident_byte, parse_string_literal,
};

/// Pre-existing intentional trailing-slash test (`format!("{}/", unpacked_dir.display())`).
const ALLOWED_PATH_FORMAT_BASELINE: &[&str] = &["crates/engine/tests/core_suite/project_merge_and_origins.rs"];

/// Explicit allowlist for standalone `.rs` files under `crates/*/src/` or `apps/*/src/`.
const ALLOWED_UNREACHED_RS: &[&str] = &[];

#[cfg(test)]
#[must_use]
pub fn check_test_hygiene(root: &Path) -> Vec<HygieneViolation> {
    let mut cache = WorkspaceRsCache::collect(root);
    let mut cfg_test_cache = CfgTestSubmoduleCache::default();
    let mut violations = cache.walk_violations.clone();
    check_test_hygiene_cached(root, &mut cache, &mut cfg_test_cache, &mut violations);
    sort_dedup_hygiene(&mut violations);
    violations
}

pub(super) fn check_test_hygiene_cached(
    root: &Path,
    cache: &mut WorkspaceRsCache,
    cfg_test_cache: &mut CfgTestSubmoduleCache,
    violations: &mut Vec<HygieneViolation>,
) {
    let files = cache.files.clone();
    for rel in &files {
        let is_platform_src = rel.starts_with("crates/platform/src/");
        let is_integration_test = matches!(rel.split('/').collect::<Vec<_>>().as_slice(), ["crates" | "apps", _, "tests", ..]);
        let is_crate_or_app_src = matches!(rel.split('/').collect::<Vec<_>>().as_slice(), ["crates" | "apps", _, "src", ..]);
        let is_test_submod = is_crate_or_app_src && cfg_test_cache.is_cfg_test_only_submodule(root, rel);
        let Some(file) = cache.get_mut(root, rel) else {
            push_hyg(violations, rel, 1, "io-error", "unreadable source file");
            continue;
        };
        check_ignore_without_reason(rel, &file.src, violations);
        if !ALLOWED_PATH_FORMAT_BASELINE.contains(&rel.as_str()) && !is_unix_only_path(rel) {
            let blanked = file.blanked().to_owned();
            if is_platform_src || is_integration_test || is_test_submod {
                check_path_format_in_range(rel, &file.src, &blanked, 0, file.src.len(), violations);
            } else if is_crate_or_app_src {
                for_each_cfg_test_item(blanked.as_bytes(), |_, body_start, item_end| {
                    check_path_format_in_range(rel, &file.src, &blanked, body_start, item_end, violations);
                });
            }
        }
    }
    check_unreached_src_rs(root, cache, &files, violations);
}

fn is_unix_only_path(rel: &str) -> bool {
    rel.ends_with("/unix.rs") || rel.ends_with("_unix.rs") || rel.contains("/unix/")
}

// ---------- Rule 1: ignore-without-reason ----------

fn check_ignore_without_reason(rel: &str, src: &str, violations: &mut Vec<HygieneViolation>) {
    let mut lex = RustLexer::new(src);
    while !lex.is_eof() {
        if lex.skip_whitespace() || lex.try_read_comment().is_some() || lex.try_skip_string_or_char().is_some() {
            continue;
        }
        let attr_start = lex.pos;
        if let Some((is_inner, inside)) = lex.try_read_attribute() {
            if !is_inner && is_ignore_without_reason(inside) {
                let line = count_newlines(src.as_bytes().get(..attr_start).unwrap_or(&[])) + 1;
                push_hyg(violations, rel, line, "ignore-without-reason", "#[ignore] without reason");
            }
            continue;
        }
        lex.advance_char();
    }
}

fn is_ignore_without_reason(inside: &str) -> bool {
    let t = inside.trim();
    if is_single_ignore_missing_reason(t) {
        return true;
    }
    if let Some(rest) = t.strip_prefix("cfg_attr")
        && let Some(inner) = rest.trim_start().strip_prefix('(').and_then(|s| s.strip_suffix(')'))
    {
        return split_top_level_commas(inner).into_iter().skip(1).any(|arg| is_single_ignore_missing_reason(arg.trim()));
    }
    false
}

fn is_single_ignore_missing_reason(attr: &str) -> bool {
    let Some(rest) = attr.strip_prefix("ignore") else { return false };
    if rest.as_bytes().first().is_some_and(|&b| is_ident_byte(b)) {
        return false;
    }
    let rest = rest.trim();
    if rest.is_empty() {
        return true;
    }
    match rest.strip_prefix('=') {
        Some(rhs) => !parse_string_literal(rhs).is_some_and(|s| !s.trim().is_empty()),
        None => true,
    }
}

fn split_top_level_commas(s: &str) -> Vec<&str> {
    let (mut out, mut depth, mut in_q, mut esc, mut start) = (Vec::new(), 0usize, false, false, 0usize);
    for (i, ch) in s.char_indices() {
        if in_q {
            if esc {
                esc = false;
            } else if ch == '\\' {
                esc = true;
            } else if ch == '"' {
                in_q = false;
            }
            continue;
        }
        match ch {
            '"' => in_q = true,
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                if let Some(seg) = s.get(start..i) {
                    out.push(seg);
                }
                start = i + 1;
            }
            _ => {}
        }
    }
    if let Some(tail) = s.get(start..) {
        out.push(tail);
    }
    out
}

// ---------- Rule 2: path-format ----------

fn check_path_format_in_range(rel: &str, src: &str, blanked: &str, start: usize, end: usize, violations: &mut Vec<HygieneViolation>) {
    let Some(slice) = src.get(start..end) else { return };
    let blank_bytes = blanked.as_bytes();
    let mut lex = RustLexer::new(slice);
    while !lex.is_eof() {
        if lex.skip_whitespace() || lex.try_read_comment().is_some() || lex.try_skip_string_or_char().is_some() {
            continue;
        }
        if let Some((false, inside)) = lex.try_read_attribute() {
            if is_unix_only_cfg_attr(inside) {
                let item_end = skip_unix_cfg_item(blank_bytes, start + lex.pos, end);
                lex.pos = item_end.saturating_sub(start).min(slice.len());
            }
            continue;
        }
        let ident_start = lex.pos;
        if let Some((_, "format")) = lex.try_read_identifier() {
            lex.skip_whitespace();
            if lex.peek() == Some(b'!') {
                lex.advance_one();
                lex.skip_whitespace();
                if lex.peek() == Some(b'(') {
                    let abs_open = start + lex.pos;
                    if let Some(abs_close) = find_matching_delim(blank_bytes, abs_open, b'(', b')')
                        && abs_close <= end
                        && is_path_format_call(src.get(abs_open + 1..abs_close).unwrap_or(""), blanked.get(abs_open + 1..abs_close).unwrap_or(""))
                    {
                        let line = count_newlines(src.as_bytes().get(..start + ident_start).unwrap_or(&[])) + 1;
                        push_hyg(violations, rel, line, "path-format", "format!(\"{}/...\", ...display())");
                    }
                }
            }
            continue;
        }
        lex.advance_char();
    }
}

fn is_path_format_call(raw_args: &str, blanked_args: &str) -> bool {
    let mut lex = RustLexer::new(raw_args);
    loop {
        if !lex.skip_whitespace() && lex.try_read_comment().is_none() {
            break;
        }
    }
    let Some(lit) = lex.try_read_raw_string().or_else(|| lex.try_read_quoted_string()) else {
        return false;
    };
    if !lit.text.contains("{}/") && !lit.text.contains("{0}/") {
        return false;
    }
    let rest_blanked = blanked_args.get(lex.pos..).unwrap_or("");
    rest_blanked.contains(".display()")
}

fn is_unix_only_cfg_attr(inside: &str) -> bool {
    let compact: String = inside.chars().filter(|c| !c.is_whitespace()).collect();
    let Some(pred) = compact.strip_prefix("cfg(").and_then(|s| s.strip_suffix(')')) else {
        return false;
    };
    is_unix_only_pred(pred)
}

fn is_unix_only_pred(pred: &str) -> bool {
    if pred == "unix" || matches!(pred, "target_os=\"linux\"" | "target_os=\"macos\"" | "target_os=\"freebsd\"") {
        return true;
    }
    if let Some(inner) = pred.strip_prefix("all(").and_then(|s| s.strip_suffix(')')) {
        return split_top_level_commas(inner).into_iter().any(is_unix_only_pred);
    }
    false
}

fn is_decl_item_at(blank_bytes: &[u8], mut pos: usize, lim: usize) -> bool {
    loop {
        while blank_bytes.get(pos).is_some_and(u8::is_ascii_whitespace) && pos < lim {
            pos += 1;
        }
        let Some(slice) = blank_bytes.get(pos..lim) else { return false };
        let word_len = slice.iter().position(|&b| !is_ident_byte(b)).unwrap_or(slice.len());
        if word_len == 0 {
            return false;
        }
        let word = slice.get(..word_len).unwrap_or(&[]);
        pos += word_len;
        match word {
            b"pub" => {
                while pos < lim && blank_bytes.get(pos).is_some_and(u8::is_ascii_whitespace) {
                    pos += 1;
                }
                if blank_bytes.get(pos) == Some(&b'(') {
                    let Some(close) = find_matching_delim(blank_bytes, pos, b'(', b')') else {
                        return false;
                    };
                    pos = close + 1;
                }
            }
            b"async" | b"unsafe" | b"const" | b"default" => {}
            b"extern" => {
                while pos < lim && blank_bytes.get(pos).is_some_and(u8::is_ascii_whitespace) {
                    pos += 1;
                }
                if blank_bytes.get(pos) == Some(&b'"') {
                    pos += 1;
                    while pos < lim && blank_bytes.get(pos) != Some(&b'"') {
                        pos += 1;
                    }
                    pos = (pos + 1).min(lim);
                }
            }
            b"fn" | b"struct" | b"enum" | b"union" | b"trait" | b"impl" | b"type" | b"mod" | b"use" | b"static" | b"let" | b"macro_rules" => {
                return true;
            }
            _ => return false,
        }
    }
}

fn skip_unix_cfg_item(blank_bytes: &[u8], mut pos: usize, limit: usize) -> usize {
    let lim = limit.min(blank_bytes.len());
    let (mut brace, mut paren, mut bracket, mut angle) = (0usize, 0usize, 0usize, 0usize);
    let (mut saw_brace, mut saw_token, mut decl_item) = (false, false, false);
    while pos < lim {
        let flat = brace == 0 && paren == 0 && bracket == 0;
        if flat
            && blank_bytes.get(pos..pos + 2) == Some(b"#[")
            && let Some(c) = find_matching_delim(blank_bytes, pos + 1, b'[', b']')
        {
            if saw_token {
                return pos;
            }
            pos = c + 1;
            continue;
        }
        let Some(&b) = blank_bytes.get(pos) else { break };
        if !saw_token && !b.is_ascii_whitespace() {
            saw_token = true;
            decl_item = is_decl_item_at(blank_bytes, pos, lim);
        }
        match b {
            b'{' => {
                if paren == 0 && bracket == 0 {
                    saw_brace = true;
                    angle = 0;
                }
                brace += 1;
            }
            b'}' => {
                let Some(next) = brace.checked_sub(1) else { return pos };
                brace = next;
                if brace == 0 && paren == 0 && bracket == 0 && saw_brace {
                    return pos + 1;
                }
            }
            b'(' => paren += 1,
            b')' => {
                let Some(next) = paren.checked_sub(1) else { return pos };
                paren = next;
            }
            b'[' => bracket += 1,
            b']' => {
                let Some(next) = bracket.checked_sub(1) else { return pos };
                bracket = next;
            }
            b'=' if flat && blank_bytes.get(pos + 1) == Some(&b'>') => {
                angle = 0;
                pos += 2;
                continue;
            }
            b'-' if flat && blank_bytes.get(pos + 1) == Some(&b'>') => {
                pos += 2;
                continue;
            }
            b'<' if flat && matches!(blank_bytes.get(pos + 1), Some(b'<' | b'=')) => {
                pos += 2;
                continue;
            }
            b'>' if flat && blank_bytes.get(pos + 1) == Some(&b'=') => {
                pos += 2;
                continue;
            }
            b'<' if flat => angle += 1,
            b'>' if flat && angle > 0 => angle -= 1,
            b';' if flat && !saw_brace => return pos + 1,
            b',' if flat && !saw_brace && !decl_item && angle == 0 => return pos + 1,
            _ => {}
        }
        pos += 1;
    }
    lim
}

// ---------- Rule 3: unreached-rs ----------

fn check_unreached_src_rs(root: &Path, cache: &mut WorkspaceRsCache, files: &[String], violations: &mut Vec<HygieneViolation>) {
    let mut all_src: BTreeSet<String> = BTreeSet::new();
    let mut queue: VecDeque<String> = VecDeque::new();
    for rel in files {
        let parts: Vec<&str> = rel.split('/').collect();
        if !matches!(parts.as_slice(), ["crates" | "apps", _, "src", ..]) {
            continue;
        }
        all_src.insert(rel.clone());
        let inside = parts.get(3..).unwrap_or(&[]);
        let is_root = matches!(inside, ["lib.rs" | "main.rs"] | ["bin", _] | ["bin", _, "main.rs"]);
        if is_root {
            queue.push_back(rel.clone());
        }
    }
    let mut visited: HashSet<String> = HashSet::new();
    while let Some(rel) = queue.pop_front() {
        if !visited.insert(rel.clone()) {
            continue;
        }
        let Some(src) = cache.get_mut(root, &rel).map(|f| f.src.clone()) else {
            push_hyg(violations, rel, 1, "io-error", "unreadable source file");
            continue;
        };
        for cand in discover_referenced_rs(&rel, &src) {
            if all_src.contains(&cand) && !visited.contains(&cand) {
                queue.push_back(cand);
            }
        }
    }
    for rel in &all_src {
        if !visited.contains(rel) && !ALLOWED_UNREACHED_RS.contains(&rel.as_str()) {
            push_hyg(violations, rel, 1, "unreached-rs", "unreferenced .rs file under src/");
        }
    }
}

fn discover_referenced_rs(rel: &str, src: &str) -> Vec<String> {
    let file_dir = rel.rsplit_once('/').map_or("", |(d, _)| d);
    let file_name = rel.rsplit_once('/').map_or(rel, |(_, f)| f);
    let parts: Vec<&str> = rel.split('/').collect();
    let is_bin_root = matches!(parts.as_slice(), ["crates" | "apps", _, "src", "bin", _]);
    let base_mod_dir = if is_bin_root || matches!(file_name, "lib.rs" | "main.rs" | "mod.rs") {
        file_dir.to_owned()
    } else {
        join_posix(file_dir, file_name.strip_suffix(".rs").unwrap_or(file_name))
    };

    let mut out = Vec::new();
    let mut pending_paths: Vec<String> = Vec::new();
    let mut has_unconditional_path = false;
    let mut brace_depth = 0usize;
    let mut inline_mods: Vec<(usize, Vec<String>)> = Vec::new();
    let mut lex = RustLexer::new(src);
    while !lex.is_eof() {
        if lex.skip_whitespace() || lex.try_read_comment().is_some() || lex.try_skip_string_or_char().is_some() {
            continue;
        }
        if let Some((is_inner, inside)) = lex.try_read_attribute() {
            if !is_inner {
                collect_path_attrs(inside, &mut pending_paths, &mut has_unconditional_path);
            }
            continue;
        }
        match lex.peek() {
            Some(b'{') => {
                brace_depth += 1;
                lex.advance_one();
                continue;
            }
            Some(b'}') => {
                if inline_mods.last().is_some_and(|(d, _)| *d == brace_depth) {
                    inline_mods.pop();
                }
                brace_depth = brace_depth.saturating_sub(1);
                lex.advance_one();
                continue;
            }
            Some(b';') => {
                pending_paths.clear();
                has_unconditional_path = false;
                lex.advance_one();
                continue;
            }
            _ => {}
        }
        let Some((_, ident)) = lex.try_read_identifier() else {
            lex.advance_char();
            continue;
        };
        if ident == "mod" {
            skip_ws_and_comments(&mut lex);
            if let Some((_, mod_name)) = lex.try_read_identifier() {
                skip_ws_and_comments(&mut lex);
                let cur_mod_dirs = current_mod_dirs(&base_mod_dir, &inline_mods);
                if lex.peek() == Some(b';') {
                    lex.advance_one();
                    if !has_unconditional_path {
                        for dir in &cur_mod_dirs {
                            out.push(join_posix(dir, &format!("{mod_name}.rs")));
                            out.push(join_posix(dir, &format!("{mod_name}/mod.rs")));
                        }
                    }
                    for p in pending_paths.drain(..) {
                        out.push(join_posix(file_dir, &p));
                        for dir in &cur_mod_dirs {
                            out.push(join_posix(dir, &p));
                        }
                    }
                    has_unconditional_path = false;
                } else if lex.peek() == Some(b'{') {
                    lex.advance_one();
                    brace_depth += 1;
                    let mut segs = std::mem::take(&mut pending_paths);
                    if !has_unconditional_path {
                        segs.push(mod_name.to_owned());
                    }
                    has_unconditional_path = false;
                    inline_mods.push((brace_depth, segs));
                }
            }
        } else if ident == "include" {
            skip_ws_and_comments(&mut lex);
            if lex.peek() == Some(b'!') {
                lex.advance_one();
                skip_ws_and_comments(&mut lex);
                if lex.peek() == Some(b'(') {
                    lex.advance_one();
                    skip_ws_and_comments(&mut lex);
                    if let Some(lit) = lex.try_read_raw_string().or_else(|| lex.try_read_quoted_string()) {
                        out.push(join_posix(file_dir, &lit.text));
                    }
                }
            }
        } else if !matches!(ident, "pub" | "crate" | "super" | "self" | "in") {
            pending_paths.clear();
            has_unconditional_path = false;
        }
    }
    out
}

fn skip_ws_and_comments(lex: &mut RustLexer<'_>) {
    while lex.skip_whitespace() || lex.try_read_comment().is_some() {}
}

fn collect_path_attrs(inside: &str, out: &mut Vec<String>, has_unconditional: &mut bool) {
    let t = inside.trim();
    if let Some(p) = parse_single_path_attr(t) {
        out.push(p);
        *has_unconditional = true;
        return;
    }
    collect_cfg_attr_paths(t, out);
}

fn collect_cfg_attr_paths(attr: &str, out: &mut Vec<String>) {
    if let Some(rest) = attr.strip_prefix("cfg_attr")
        && let Some(inner) = rest.trim_start().strip_prefix('(').and_then(|s| s.strip_suffix(')'))
    {
        for arg in split_top_level_commas(inner).into_iter().skip(1) {
            let trimmed = arg.trim();
            if let Some(p) = parse_single_path_attr(trimmed) {
                out.push(p);
            } else {
                collect_cfg_attr_paths(trimmed, out);
            }
        }
    }
}

fn parse_single_path_attr(inside: &str) -> Option<String> {
    let rest = inside.trim().strip_prefix("path")?;
    if rest.as_bytes().first().is_some_and(|&b| is_ident_byte(b)) {
        return None;
    }
    let rhs = rest.trim_start().strip_prefix('=')?;
    parse_string_literal(rhs)
}

fn current_mod_dirs(base: &str, inline_mods: &[(usize, Vec<String>)]) -> Vec<String> {
    let mut dirs = vec![base.to_owned()];
    for (_, segs) in inline_mods {
        let mut next = Vec::with_capacity(dirs.len().saturating_mul(segs.len()));
        for d in &dirs {
            for s in segs {
                next.push(join_posix(d, s));
            }
        }
        dirs = next;
    }
    dirs
}

fn join_posix(base: &str, rel: &str) -> String {
    let mut parts: Vec<&str> = base.split('/').filter(|s| !s.is_empty()).collect();
    let norm = rel.replace('\\', "/");
    for seg in norm.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            s => parts.push(s),
        }
    }
    parts.join("/")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan_util::test_support::TestDir;

    #[test]
    fn ignore_without_reason_rejects_bare_and_empty_and_allows_reasoned() {
        let dir = TestDir::new("hyg-ignore");
        dir.write(
            "crates/a/tests/suite/t.rs",
            concat!(
                "#[test]\n#[ignore]\nfn bare() {}\n",
                "#[test]\n#[ignore = \"\"]\nfn empty() {}\n",
                "#[test]\n#[ignore = \"   \"]\nfn blank() {}\n",
                "#[test]\n#[cfg_attr(windows, ignore)]\nfn cfg_bare() {}\n",
                "#[test]\n#[ignore = \"slow benchmark\"]\nfn good() {}\n",
                "#[test]\n#[cfg_attr(windows, ignore = \"unix only\")]\nfn cfg_good() {}\n",
                "// #[ignore] inside comment\n",
                "const S: &str = \"#[ignore]\";\n",
            ),
        );
        let viols: Vec<usize> = check_test_hygiene(dir.path()).into_iter().filter(|v| v.rule == "ignore-without-reason").map(|v| v.line).collect();
        assert_eq!(viols, vec![2, 5, 8, 11]);
    }

    #[test]
    fn path_format_rejects_slash_display_and_skips_unix_only_and_non_path() {
        let dir = TestDir::new("hyg-path-fmt");
        dir.write(
            "crates/platform/src/lib.rs",
            concat!(
                "pub fn bad(d: &std::path::Path) -> String { format!(\"{}/child\", d.display()) }\n",
                "pub fn ok_err(d: &std::path::Path) -> String { format!(\"failed: {}\", d.display()) }\n",
                "#[cfg(unix)]\npub fn unix_only(d: &std::path::Path) -> String { format!(\"{}/unix\", d.display()) }\n",
            ),
        );
        dir.write(
            "crates/engine/src/lib.rs",
            concat!(
                "pub fn prod_ok(d: &std::path::Path) -> String { format!(\"{}/not_in_scope\", d.display()) }\n",
                "#[cfg(test)]\nmod tests {\n",
                "    fn bad_test(d: &std::path::Path) -> String { format!(\"{}/sub\", d.display()) }\n",
                "    #[cfg(target_os = \"linux\")]\n",
                "    fn linux_ok(d: &std::path::Path) -> String { format!(\"{}/linux\", d.display()) }\n",
                "}\n",
            ),
        );
        dir.write("crates/engine/tests/suite/t.rs", "fn bad_int(p: &std::path::Path) -> String { format!(\"{0}/x\", p.display()) }\n");
        let hits: Vec<(String, usize)> =
            check_test_hygiene(dir.path()).into_iter().filter(|v| v.rule == "path-format").map(|v| (v.path, v.line)).collect();
        assert_eq!(
            hits,
            vec![
                (String::from("crates/engine/src/lib.rs"), 4),
                (String::from("crates/engine/tests/suite/t.rs"), 1),
                (String::from("crates/platform/src/lib.rs"), 1),
            ]
        );
    }

    #[test]
    fn unreached_rs_detects_orphans_and_follows_mod_path_inline_and_include() {
        let dir = TestDir::new("hyg-unreached");
        dir.write(
            "crates/a/src/lib.rs",
            concat!("mod child;\n", "#[path = \"alt.rs\"]\nmod renamed;\n", "mod inline_m { mod nested; }\n", "include!(\"inc.rs\");\n",),
        );
        dir.write("crates/a/src/child/mod.rs", "mod leaf;\n");
        dir.write("crates/a/src/child/leaf.rs", "pub fn x() {}\n");
        dir.write("crates/a/src/alt.rs", "pub fn y() {}\n");
        dir.write("crates/a/src/inline_m/nested.rs", "pub fn z() {}\n");
        dir.write("crates/a/src/inc.rs", "pub const C: u32 = 1;\n");
        dir.write("crates/a/src/orphan.rs", "pub fn dead() {}\n");
        dir.write("apps/app/src/bin/tool.rs", "fn main() {}\n");
        dir.write("apps/app/src/stale.rs", "pub fn dead2() {}\n");
        let orphans: Vec<String> = check_test_hygiene(dir.path()).into_iter().filter(|v| v.rule == "unreached-rs").map(|v| v.path).collect();
        assert_eq!(orphans, vec!["apps/app/src/stale.rs", "crates/a/src/orphan.rs"]);
    }

    #[test]
    fn cb1260_skip_unix_cfg_item_stops_on_tail_expr_match_arm_and_closing_brace() {
        let dir = TestDir::new("hyg-cb1260");
        dir.write(
            "crates/platform/src/lib.rs",
            concat!(
                "pub fn tail_expr(p: &std::path::Path) -> String {\n",
                "    #[cfg(unix)]\n",
                "    format!(\"{}/a\", p.display())\n",
                "    #[cfg(not(unix))]\n",
                "    format!(\"{}/b\", p.display())\n",
                "}\n",
                "pub fn match_arm(k: u8, p: &std::path::Path) -> String {\n",
                "    match k {\n",
                "        #[cfg(unix)]\n",
                "        0 => format!(\"{}/u\", p.display()),\n",
                "        #[cfg(not(unix))]\n",
                "        0 => format!(\"{}/w\", p.display()),\n",
                "        _ => String::new(),\n",
                "    }\n",
                "}\n",
                "pub fn inner_block(p: &std::path::Path) -> String {\n",
                "    {\n",
                "        #[cfg(unix)]\n",
                "        return format!(\"{}/u\", p.display())\n",
                "    }\n",
                "    format!(\"{}/after\", p.display())\n",
                "}\n",
                "#[cfg(unix)]\n",
                "pub fn generic_where<A, B>(p: &std::path::Path) -> String\n",
                "where\n",
                "    A: Clone,\n",
                "    B: Copy,\n",
                "{\n",
                "    format!(\"{}/gen\", p.display())\n",
                "}\n",
            ),
        );
        let hits: Vec<usize> = check_test_hygiene(dir.path()).into_iter().filter(|v| v.rule == "path-format").map(|v| v.line).collect();
        assert_eq!(hits, vec![5, 12, 21], "expected non-unix tail/arm/after lines to be flagged, got {hits:?}");
    }

    #[test]
    fn cb1264_unreached_rs_handles_src_bin_roots_and_cfg_attr_paths() {
        let dir = TestDir::new("hyg-cb1264");
        dir.write(
            "crates/a/src/bin/tool.rs",
            concat!(
                "mod helper;\n",
                "#[cfg_attr(unix, path = \"os_unix.rs\")]\n",
                "#[cfg_attr(windows, path = \"os_win.rs\")]\n",
                "mod os;\n",
                "fn main() {}\n",
            ),
        );
        dir.write("crates/a/src/bin/helper/mod.rs", "pub fn help() {}\n");
        dir.write("crates/a/src/bin/os_unix.rs", "pub fn os() {}\n");
        dir.write("crates/a/src/bin/os_win.rs", "pub fn os() {}\n");
        let orphans: Vec<String> = check_test_hygiene(dir.path()).into_iter().filter(|v| v.rule == "unreached-rs").map(|v| v.path).collect();
        assert!(orphans.is_empty(), "expected no orphans under src/bin, got {orphans:?}");
    }

    #[test]
    fn cb1270_unreadable_or_non_utf8_test_and_root_files_emit_io_error() {
        let dir = TestDir::new("hyg-cb1270");
        std::fs::create_dir_all(dir.join("crates/a/tests/suite")).unwrap();
        std::fs::write(dir.join("crates/a/tests/suite/bad.rs"), [0xFF, 0xFE, 0xFD]).unwrap();
        std::fs::create_dir_all(dir.join("crates/a/src")).unwrap();
        std::fs::write(dir.join("crates/a/src/lib.rs"), [0xFF, 0xFE, 0xFD]).unwrap();
        let io_errs: Vec<String> = check_test_hygiene(dir.path()).into_iter().filter(|v| v.rule == "io-error").map(|v| v.path).collect();
        assert_eq!(io_errs, vec!["crates/a/src/lib.rs", "crates/a/tests/suite/bad.rs"]);
    }
}
