//! Production source hygiene checks (raw `std::process`, UI raw I/O, and `use`-tree expansion).

use std::path::Path;

use super::deps::{ALLOWED_RAW_PROCESS_BASELINE, ALLOWED_UI_IO_BASELINE};
#[cfg(test)]
use super::sort_dedup_hygiene;
use super::{HygieneViolation, WorkspaceRsCache, push_hyg};
use crate::rust_lex::{CfgTestSubmoduleCache, is_word_at};
use crate::scan_util::next_ident_pattern_match;

const RAW_PROCESS_PATTERNS: &str = "std::process::Command::new std::process::Command process::Command::new process::Command std::process::*";
const UI_IO_SHARED_PATHS: &str = "std::fs::write fs::write std::fs::remove_file fs::remove_file std::fs::remove_dir_all fs::remove_dir_all std::fs::remove_dir fs::remove_dir std::fs::create_dir_all fs::create_dir_all std::fs::create_dir fs::create_dir std::fs::set_permissions fs::set_permissions std::fs::hard_link fs::hard_link std::os::unix::fs::symlink os::unix::fs::symlink unix::fs::symlink fs::symlink std::os::unix::fs::* os::unix::fs::* unix::fs::* std::os::windows::fs::symlink_file std::os::windows::fs::symlink_dir os::windows::fs::symlink_file os::windows::fs::symlink_dir windows::fs::symlink_file windows::fs::symlink_dir fs::symlink_file fs::symlink_dir std::os::windows::fs::* os::windows::fs::* windows::fs::* std::fs::copy fs::copy std::fs::rename fs::rename std::fs::* std::process::Command process::Command std::process::*";
const UI_IO_EXTRA_EXPR: &str =
    "std::fs::File::create_new File::create_new std::fs::File::create File::create std::fs::File::options File::options OpenOptions Command::new";
const UI_IO_EXTRA_USE: &str = "std::fs::File fs::File std::fs::OpenOptions fs::OpenOptions";
const UI_IO_MOD_ALIASES: &str = "std::fs fs std::os os std::os::unix os::unix unix std::os::unix::fs os::unix::fs unix::fs std::os::windows os::windows windows std::os::windows::fs os::windows::fs windows::fs std::process process";

const RAW_PROCESS_PREFILTER: &[&str] = &["process"];
const UI_IO_PREFILTER: &[&str] = &["fs", "os", "process", "OpenOptions", "Command", "File"];

#[cfg(test)]
#[must_use]
pub fn check_source_hygiene(root: &Path) -> Vec<HygieneViolation> {
    let mut cache = WorkspaceRsCache::collect(root);
    let mut violations = cache.walk_violations.clone();
    check_source_hygiene_cached(root, &mut cache, &mut violations);
    sort_dedup_hygiene(&mut violations);
    violations
}

pub(super) fn check_source_hygiene_cached(root: &Path, cache: &mut WorkspaceRsCache, violations: &mut Vec<HygieneViolation>) {
    let mut cfg_test_cache = CfgTestSubmoduleCache::default();
    let files = cache.files.clone();
    for rel in files {
        let in_ui_path = rel.starts_with("crates/ui-egui/src/");
        let exempt_by_path = rel.starts_with("crates/platform/src/")
            || rel.starts_with("xtask/")
            || rel.starts_with("tools/")
            || rel.starts_with("tests/")
            || matches!(rel.split('/').collect::<Vec<_>>().as_slice(), ["crates" | "apps" | "tools", _, "tests", ..]);
        if exempt_by_path && !in_ui_path {
            continue;
        }
        let is_test_submod = cfg_test_cache.is_cfg_test_only_submodule(root, &rel);
        let exempt_process = exempt_by_path || is_test_submod;
        let in_ui_src = in_ui_path && !is_test_submod;
        if exempt_process && !in_ui_src {
            continue;
        }
        let Some(file) = cache.get_mut(root, &rel) else {
            push_hyg(violations, rel, 1, "io-error", "unreadable source file");
            continue;
        };
        let prod = file.prod();
        if !exempt_process && !ALLOWED_RAW_PROCESS_BASELINE.contains(&rel.as_str()) {
            scan_patterns(&rel, prod, "raw-process", &[RAW_PROCESS_PATTERNS], RAW_PROCESS_PREFILTER, violations);
            scan_use_statements(
                &rel,
                prod,
                "raw-process",
                &["std::process::Command process::Command std::process::*"],
                "std::process process",
                violations,
            );
        }
        if in_ui_src && !ALLOWED_UI_IO_BASELINE.contains(&rel.as_str()) {
            scan_patterns(&rel, prod, "ui-raw-io", &[UI_IO_SHARED_PATHS, UI_IO_EXTRA_EXPR], UI_IO_PREFILTER, violations);
            scan_use_statements(&rel, prod, "ui-raw-io", &[UI_IO_SHARED_PATHS, UI_IO_EXTRA_USE], UI_IO_MOD_ALIASES, violations);
        }
    }
}

pub(crate) fn collapse_colon_whitespace(src: &str) -> (String, Vec<usize>) {
    let (bytes, mut out, mut lines, mut i, mut line) =
        (src.as_bytes(), String::with_capacity(src.len()), Vec::with_capacity(src.len()), 0usize, 1usize);
    while i < bytes.len() {
        if bytes[i].is_ascii_whitespace() {
            let (mut j, mut nl) = (i, 0usize);
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                (nl, j) = (nl + usize::from(bytes[j] == b'\n'), j + 1);
            }
            if bytes[j..].starts_with(b"::") || out.ends_with("::") {
                (line, i) = (line + nl, j);
            } else {
                for &b in bytes.get(i..j).unwrap_or(&[]) {
                    out.push(char::from(b));
                    lines.push(line);
                    line += usize::from(b == b'\n');
                }
                i = j;
            }
            continue;
        }
        let ch = src.get(i..).and_then(|s| s.chars().next()).unwrap_or(' ');
        out.push(ch);
        lines.extend(std::iter::repeat_n(line, ch.len_utf8()));
        (line, i) = (line + usize::from(ch == '\n'), i + ch.len_utf8());
    }
    (out, lines)
}

fn scan_patterns(rel: &str, prod_src: &str, rule: &'static str, groups: &[&'static str], prefilter: &[&str], out: &mut Vec<HygieneViolation>) {
    if !prefilter.iter().any(|kw| prod_src.contains(kw)) {
        return;
    }
    let (compact, line_of_byte) = collapse_colon_whitespace(prod_src);
    let pats: Vec<&'static str> = groups.iter().flat_map(|g| g.split_ascii_whitespace()).collect();
    let mut pos = 0usize;
    while let Some((hit, pat)) = next_ident_pattern_match(&compact, pos, &pats) {
        push_hyg(out, rel, line_of_byte.get(hit).copied().unwrap_or(1), rule, pat);
        pos = hit + pat.len();
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct UseBinding {
    pub(crate) path: String,
    pub(crate) alias: Option<String>,
}

fn scan_use_statements(
    rel: &str,
    prod_src: &str,
    rule: &'static str,
    banned_paths: &[&'static str],
    banned_mods: &'static str,
    out: &mut Vec<HygieneViolation>,
) {
    if !prod_src.contains("use") {
        return;
    }
    for (line, stmt) in collect_use_statements(prod_src) {
        let mut expanded = Vec::new();
        expand_use_tree_items("", &stmt, &mut expanded);
        for item in expanded {
            let norm = item.path.strip_prefix("::").unwrap_or(&item.path);
            for pat in banned_paths.iter().flat_map(|g| g.split_ascii_whitespace()).filter(|&p| norm == p) {
                push_hyg(out, rel, line, rule, pat);
            }
            if item.alias.is_some() {
                for mp in banned_mods.split_ascii_whitespace().filter(|&p| norm == p) {
                    push_hyg(out, rel, line, rule, mp);
                }
            }
        }
    }
}

pub(crate) fn collect_use_statements(prod_src: &str) -> Vec<(usize, String)> {
    let (bytes, mut stmts, mut i, mut line) = (prod_src.as_bytes(), Vec::new(), 0usize, 1usize);
    while i < bytes.len() {
        if bytes[i] == b'\n' {
            (line, i) = (line + 1, i + 1);
            continue;
        }
        if is_word_at(bytes, i, b"use") && bytes.get(i + 3).is_some_and(u8::is_ascii_whitespace) {
            let stmt_line = line;
            i += 3;
            let mut buf = String::new();
            while i < bytes.len() && bytes[i] != b';' {
                if bytes[i].is_ascii_whitespace() {
                    line += usize::from(bytes[i] == b'\n');
                    if !buf.is_empty() && !buf.ends_with(' ') {
                        buf.push(' ');
                    }
                    i += 1;
                } else {
                    let ch = prod_src.get(i..).and_then(|s| s.chars().next()).unwrap_or(' ');
                    buf.push(ch);
                    i += ch.len_utf8();
                }
            }
            if bytes.get(i) == Some(&b';') {
                stmts.push((stmt_line, buf));
                i += 1;
            }
            continue;
        }
        i += 1;
    }
    stmts
}

pub(crate) fn expand_use_tree_items(prefix: &str, tree: &str, out: &mut Vec<UseBinding>) {
    let trimmed = tree.trim();
    if trimmed.is_empty() {
        return;
    }
    if let Some((head, inner)) = trimmed.split_once('{').and_then(|(h, r)| r.strip_suffix('}').map(|i| (h, i))) {
        let sub: String = head.chars().filter(|c| !c.is_whitespace()).collect();
        let seg = sub.trim_end_matches("::");
        let next_pfx = match (prefix.is_empty(), seg.is_empty()) {
            (true, _) => seg.to_owned(),
            (false, true) => prefix.to_owned(),
            (false, false) => format!("{prefix}::{seg}"),
        };
        let (mut depth, mut start) = (0usize, 0usize);
        for (i, ch) in inner.char_indices() {
            match ch {
                '{' => depth += 1,
                '}' => depth = depth.saturating_sub(1),
                ',' if depth == 0 => {
                    expand_use_tree_items(&next_pfx, inner.get(start..i).unwrap_or(""), out);
                    start = i + 1;
                }
                _ => {}
            }
        }
        return expand_use_tree_items(&next_pfx, inner.get(start..).unwrap_or(""), out);
    }
    let (item_path, alias) = trimmed
        .match_indices("as")
        .find(|&(i, _)| {
            i > 0 && trimmed.as_bytes()[i - 1].is_ascii_whitespace() && trimmed.as_bytes().get(i + 2).is_some_and(u8::is_ascii_whitespace)
        })
        .and_then(|(i, _)| {
            let (h, t) = trimmed.split_at_checked(i)?;
            let a = t.strip_prefix("as")?.trim();
            Some((h.trim(), (!a.is_empty()).then_some(a)))
        })
        .unwrap_or((trimmed, None));
    let compact: String = item_path.chars().filter(|c| !c.is_whitespace()).collect();
    if compact.is_empty() {
        return;
    }
    let resolved = if compact == "self" {
        prefix.to_owned()
    } else if prefix.is_empty() {
        compact
    } else {
        format!("{prefix}::{compact}")
    };
    if !resolved.is_empty() {
        out.push(UseBinding { path: resolved, alias: alias.map(str::to_owned) });
    }
}
