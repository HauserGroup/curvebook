//! Production source hygiene checks (raw `std::process`, UI raw I/O, and `use`-tree expansion).

use std::collections::BTreeSet;
use std::path::Path;

use super::deps::{ALLOWED_RAW_AMBIENT_FS_BASELINE, ALLOWED_RAW_PROCESS_BASELINE, ALLOWED_UI_IO_BASELINE};
#[cfg(test)]
use super::sort_dedup_hygiene;
use super::{HygieneViolation, WorkspaceRsCache, push_hyg};
use crate::rust_lex::{CfgTestSubmoduleCache, is_word_at};
use crate::scan_util::next_ident_pattern_match;

const RAW_PROCESS_PATTERNS: &str = "std::process::Command::new std::process::Command process::Command::new process::Command std::process::*";
const RAW_THREAD_SPAWN_PATTERNS: &str = "std::thread::spawn thread::spawn";
const RAW_AMBIENT_FS_PATTERNS: &str =
    "std::fs::OpenOptions fs::OpenOptions std::fs::canonicalize fs::canonicalize File::options Path::canonicalize PathBuf::canonicalize";
const UI_IO_SHARED_PATHS: &str = "std::fs::write fs::write std::fs::remove_file fs::remove_file std::fs::remove_dir_all fs::remove_dir_all std::fs::remove_dir fs::remove_dir std::fs::create_dir_all fs::create_dir_all std::fs::create_dir fs::create_dir std::fs::set_permissions fs::set_permissions std::fs::hard_link fs::hard_link std::os::unix::fs::symlink os::unix::fs::symlink unix::fs::symlink fs::symlink std::os::unix::fs::* os::unix::fs::* unix::fs::* std::os::windows::fs::symlink_file std::os::windows::fs::symlink_dir os::windows::fs::symlink_file os::windows::fs::symlink_dir windows::fs::symlink_file windows::fs::symlink_dir fs::symlink_file fs::symlink_dir std::os::windows::fs::* os::windows::fs::* windows::fs::* std::fs::copy fs::copy std::fs::rename fs::rename std::fs::* std::process::Command process::Command std::process::*";
const UI_IO_EXTRA_EXPR: &str =
    "std::fs::File::create_new File::create_new std::fs::File::create File::create std::fs::File::options File::options OpenOptions Command::new";
const UI_IO_EXTRA_USE: &str = "std::fs::File fs::File std::fs::OpenOptions fs::OpenOptions";
const UI_IO_MOD_ALIASES: &str = "std::fs fs std::os os std::os::unix os::unix unix std::os::unix::fs os::unix::fs unix::fs std::os::windows os::windows windows std::os::windows::fs os::windows::fs windows::fs std::process process";

const RAW_PROCESS_PREFILTER: &[&str] = &["process"];
const RAW_THREAD_SPAWN_PREFILTER: &[&str] = &["spawn"];
const RAW_AMBIENT_FS_PREFILTER: &[&str] = &["OpenOptions", "canonicalize", "options"];
const UI_IO_PREFILTER: &[&str] = &["fs", "os", "process", "OpenOptions", "Command", "File"];

struct HygieneBaselines<'a> {
    raw_process: &'a [&'a str],
    raw_ambient_fs: &'a [&'a str],
    ui_io: &'a [&'a str],
}

#[cfg(test)]
#[must_use]
pub fn check_source_hygiene(root: &Path) -> Vec<HygieneViolation> {
    check_source_hygiene_with_baselines(root, &[], &[], &[])
}

#[cfg(test)]
#[must_use]
pub fn check_source_hygiene_with_baselines(root: &Path, raw_process: &[&str], raw_ambient_fs: &[&str], ui_io: &[&str]) -> Vec<HygieneViolation> {
    let mut cache = WorkspaceRsCache::collect(root);
    let mut cfg_test_cache = CfgTestSubmoduleCache::default();
    let mut violations = cache.walk_violations.clone();
    check_source_hygiene_cached_with_baselines(
        root,
        &mut cache,
        &mut cfg_test_cache,
        HygieneBaselines { raw_process, raw_ambient_fs, ui_io },
        &mut violations,
    );
    sort_dedup_hygiene(&mut violations);
    violations
}

pub(super) fn check_source_hygiene_cached(
    root: &Path,
    cache: &mut WorkspaceRsCache,
    cfg_test_cache: &mut CfgTestSubmoduleCache,
    violations: &mut Vec<HygieneViolation>,
) {
    check_source_hygiene_cached_with_baselines(
        root,
        cache,
        cfg_test_cache,
        HygieneBaselines {
            raw_process: ALLOWED_RAW_PROCESS_BASELINE,
            raw_ambient_fs: ALLOWED_RAW_AMBIENT_FS_BASELINE,
            ui_io: ALLOWED_UI_IO_BASELINE,
        },
        violations,
    );
}

fn check_source_hygiene_cached_with_baselines(
    root: &Path,
    cache: &mut WorkspaceRsCache,
    cfg_test_cache: &mut CfgTestSubmoduleCache,
    baselines: HygieneBaselines<'_>,
    violations: &mut Vec<HygieneViolation>,
) {
    let mut used_raw_process: BTreeSet<String> = BTreeSet::new();
    let mut used_raw_ambient_fs: BTreeSet<String> = BTreeSet::new();
    let mut used_ui_io: BTreeSet<String> = BTreeSet::new();
    let files = cache.files.clone();
    for rel in files {
        let in_ui_path = rel.starts_with("crates/ui-egui/src/") || rel.starts_with("crates/ui-kit/src/") || rel.starts_with("crates/ui-state/src/");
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
        let in_ambient_fs_scope = !exempt_process
            && (rel.starts_with("crates/ui-egui/src/")
                || rel.starts_with("crates/ui-os/src/")
                || rel.starts_with("crates/ui-kit/src/")
                || rel.starts_with("crates/ui-state/src/")
                || rel.starts_with("crates/engine/src/")
                || rel.starts_with("crates/mcp/src/")
                || rel.starts_with("crates/format/src/")
                || rel.starts_with("crates/format-core/src/")
                || rel.starts_with("crates/format-pzfx/src/")
                || rel.starts_with("crates/format-archive/src/")
                || rel.starts_with("crates/format-xlsx/src/")
                || matches!(rel.split('/').collect::<Vec<_>>().as_slice(), ["apps", _, "src", ..]));
        let in_inline_locale_scope = (in_ui_src && rel != "crates/ui-egui/src/i18n.rs")
            || (!exempt_process && matches!(rel.split('/').collect::<Vec<_>>().as_slice(), ["apps", _, "src", ..]));
        {
            let prod = file.prod();
            if !exempt_process {
                let in_baseline = baselines.raw_process.contains(&rel.as_str());
                let mut probe = Vec::new();
                let target = if in_baseline { &mut probe } else { &mut *violations };
                scan_patterns(&rel, prod, "raw-process", &[RAW_PROCESS_PATTERNS], RAW_PROCESS_PREFILTER, target);
                scan_use_statements(
                    &rel,
                    prod,
                    "raw-process",
                    &["std::process::Command process::Command std::process::*"],
                    "std::process process",
                    target,
                );
                if in_baseline && !probe.is_empty() {
                    used_raw_process.insert(rel.clone());
                }
            }
            if !exempt_process {
                scan_patterns(&rel, prod, "raw-thread-spawn", &[RAW_THREAD_SPAWN_PATTERNS], RAW_THREAD_SPAWN_PREFILTER, violations);
                scan_use_statements(&rel, prod, "raw-thread-spawn", &[RAW_THREAD_SPAWN_PATTERNS, "std::thread::*"], "std::thread thread", violations);
            }
            if in_ambient_fs_scope {
                let in_baseline = baselines.raw_ambient_fs.contains(&rel.as_str());
                let mut probe = Vec::new();
                let target = if in_baseline { &mut probe } else { &mut *violations };
                scan_patterns(&rel, prod, "raw-ambient-fs", &[RAW_AMBIENT_FS_PATTERNS], RAW_AMBIENT_FS_PREFILTER, target);
                scan_use_statements(&rel, prod, "raw-ambient-fs", &[RAW_AMBIENT_FS_PATTERNS, "std::fs::*"], "std::fs fs", target);
                scan_canonicalize_method_calls(&rel, prod, target);
                if in_baseline && !probe.is_empty() {
                    used_raw_ambient_fs.insert(rel.clone());
                }
            }
            if in_ui_src {
                let in_baseline = baselines.ui_io.contains(&rel.as_str());
                let mut probe = Vec::new();
                let target = if in_baseline { &mut probe } else { &mut *violations };
                scan_patterns(&rel, prod, "ui-raw-io", &[UI_IO_SHARED_PATHS, UI_IO_EXTRA_EXPR], UI_IO_PREFILTER, target);
                scan_use_statements(&rel, prod, "ui-raw-io", &[UI_IO_SHARED_PATHS, UI_IO_EXTRA_USE], UI_IO_MOD_ALIASES, target);
                if in_baseline && !probe.is_empty() {
                    used_ui_io.insert(rel.clone());
                }
            }
            if in_inline_locale_scope {
                scan_inline_locale_match(&rel, prod, violations);
            }
        }
        if in_ui_src {
            let prod_lits = file.prod_with_literals();
            scan_ui_locale_corrupt(&rel, prod_lits, violations);
        }
    }
    emit_stale_baselines(
        cache,
        baselines.raw_process,
        &used_raw_process,
        "ALLOWED_RAW_PROCESS_BASELINE entry no longer exists; remove it",
        "ALLOWED_RAW_PROCESS_BASELINE entry no longer triggers raw-process; remove it",
        violations,
    );
    emit_stale_baselines(
        cache,
        baselines.raw_ambient_fs,
        &used_raw_ambient_fs,
        "ALLOWED_RAW_AMBIENT_FS_BASELINE entry no longer exists; remove it",
        "ALLOWED_RAW_AMBIENT_FS_BASELINE entry no longer triggers raw-ambient-fs; remove it",
        violations,
    );
    emit_stale_baselines(
        cache,
        baselines.ui_io,
        &used_ui_io,
        "ALLOWED_UI_IO_BASELINE entry no longer exists; remove it",
        "ALLOWED_UI_IO_BASELINE entry no longer triggers ui-raw-io; remove it",
        violations,
    );
}

fn emit_stale_baselines(
    cache: &WorkspaceRsCache,
    baseline: &[&str],
    used: &BTreeSet<String>,
    missing_msg: &'static str,
    unused_msg: &'static str,
    violations: &mut Vec<HygieneViolation>,
) {
    for &entry in baseline {
        if cache.files.binary_search_by(|f| f.as_str().cmp(entry)).is_err() {
            push_hyg(violations, entry, 1, "stale-baseline", missing_msg);
        } else if !used.contains(entry) {
            push_hyg(violations, entry, 1, "stale-baseline", unused_msg);
        }
    }
}

pub(crate) fn collapse_colon_whitespace(src: &str) -> (String, Vec<usize>) {
    let (bytes, mut out, mut lines, mut i, mut line) =
        (src.as_bytes(), String::with_capacity(src.len()), Vec::with_capacity(src.len()), 0usize, 1usize);
    while let Some(&b) = bytes.get(i) {
        if b.is_ascii_whitespace() {
            let (mut j, mut nl) = (i, 0usize);
            while let Some(&ws) = bytes.get(j) {
                if !ws.is_ascii_whitespace() {
                    break;
                }
                (nl, j) = (nl + usize::from(ws == b'\n'), j + 1);
            }
            if bytes.get(j..).is_some_and(|s| s.starts_with(b"::")) || out.ends_with("::") {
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

/// Flag the method form `p.canonicalize()`, which names no banned path (CB-1143).
fn scan_canonicalize_method_calls(rel: &str, prod_src: &str, out: &mut Vec<HygieneViolation>) {
    const METHOD: &str = "canonicalize";
    for (pos, _) in prod_src.match_indices(METHOD) {
        let before = prod_src.get(..pos).unwrap_or("");
        let after = prod_src.get(pos + METHOD.len()..).unwrap_or("");
        if before.trim_end().ends_with('.') && after.trim_start().starts_with('(') {
            push_hyg(out, rel, 1 + before.matches('\n').count(), "raw-ambient-fs", ".canonicalize()");
        }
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
    while let Some(&b) = bytes.get(i) {
        if b == b'\n' {
            (line, i) = (line + 1, i + 1);
            continue;
        }
        if is_word_at(bytes, i, b"use") && bytes.get(i + 3).is_some_and(u8::is_ascii_whitespace) {
            let stmt_line = line;
            i += 3;
            let mut buf = String::new();
            while let Some(&cur) = bytes.get(i) {
                if cur == b';' {
                    break;
                }
                if cur.is_ascii_whitespace() {
                    line += usize::from(cur == b'\n');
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
            i.checked_sub(1).and_then(|k| trimmed.as_bytes().get(k)).is_some_and(u8::is_ascii_whitespace)
                && trimmed.as_bytes().get(i + 2).is_some_and(u8::is_ascii_whitespace)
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

fn scan_inline_locale_match(rel: &str, prod_src: &str, out: &mut Vec<HygieneViolation>) {
    if !prod_src.contains("match") || !prod_src.contains("locale") {
        return;
    }
    let bytes = prod_src.as_bytes();
    let (mut i, mut line) = (0usize, 1usize);
    while let Some(&b) = bytes.get(i) {
        if b == b'\n' {
            line += 1;
            i += 1;
            continue;
        }
        if is_word_at(bytes, i, b"match") && i.checked_sub(1).and_then(|k| bytes.get(k)) != Some(&b'.') {
            let match_line = line;
            let mut j = i + 5;
            let mut nl = 0usize;
            while let Some(&ws) = bytes.get(j) {
                if !ws.is_ascii_whitespace() {
                    break;
                }
                nl += usize::from(ws == b'\n');
                j += 1;
            }
            if j > i + 5 && is_word_at(bytes, j, b"locale") {
                push_hyg(out, rel, match_line, "inline-locale-match", "match locale");
                line += nl;
                i = j + 6;
                continue;
            }
        }
        i += 1;
    }
}

fn scan_ui_locale_corrupt(rel: &str, prod_with_literals: &str, out: &mut Vec<HygieneViolation>) {
    if !prod_with_literals.contains(".replace") {
        return;
    }
    let bytes = prod_with_literals.as_bytes();
    let mut pos = 0usize;
    while let Some(offset) = prod_with_literals.get(pos..).and_then(|s| s.find(".replace")) {
        let hit = pos + offset;
        let after_name = hit + ".replace".len();
        pos = after_name;
        if bytes.get(after_name).is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_') {
            continue;
        }
        let Some(rest) = prod_with_literals.get(after_name..) else { continue };
        let Some(inner) = rest.trim_start().strip_prefix('(') else { continue };
        let inner = inner.trim_start();
        let (first_pat, after_first) = if let Some(tail) = inner.strip_prefix("','") {
            (".replace(',', \".\")", tail)
        } else if let Some(tail) = inner.strip_prefix("\",\"") {
            (".replace(\",\", \".\")", tail)
        } else {
            continue;
        };
        let Some(after_comma) = after_first.trim_start().strip_prefix(',') else { continue };
        let Some(after_dot) = after_comma.trim_start().strip_prefix("\".\"") else { continue };
        if after_dot.trim_start().starts_with(')') {
            let line = bytes.get(..hit).map_or(1, |prefix| prefix.iter().filter(|&&b| b == b'\n').count() + 1);
            push_hyg(out, rel, line, "ui-locale-corrupt", first_pat);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan_util::test_support::TestDir;

    #[test]
    fn ui_locale_corrupt_flags_comma_to_dot_replace_in_prod_ui_only() {
        let dir = TestDir::new("hygiene-locale");
        dir.write("crates/ui-egui/src/bad_char.rs", "pub fn f(s: &str) -> String { s.replace(',', \".\") }\n");
        dir.write("crates/ui-egui/src/bad_str.rs", "pub fn f(s: &str) -> String { s.replace(\",\", \".\") }\n");
        dir.write(
            "crates/ui-egui/src/ok.rs",
            "// s.replace(',', \".\")\npub fn f(s: &str) -> String { s.replace('-', \"_\") }\n#[cfg(test)] mod t { fn x(s: &str) { let _ = s.replace(',', \".\"); } }\n",
        );
        dir.write("crates/engine/src/non_ui.rs", "pub fn f(s: &str) -> String { s.replace(',', \".\") }\n");
        let hyg = check_source_hygiene(dir.path());
        assert!(hyg.iter().any(|v| v.path == "crates/ui-egui/src/bad_char.rs" && v.rule == "ui-locale-corrupt"), "{hyg:?}");
        assert!(hyg.iter().any(|v| v.path == "crates/ui-egui/src/bad_str.rs" && v.rule == "ui-locale-corrupt"), "{hyg:?}");
        assert!(!hyg.iter().any(|v| v.path == "crates/ui-egui/src/ok.rs" && v.rule == "ui-locale-corrupt"), "{hyg:?}");
        assert!(!hyg.iter().any(|v| v.path == "crates/engine/src/non_ui.rs" && v.rule == "ui-locale-corrupt"), "{hyg:?}");
    }

    #[test]
    fn raw_ambient_fs_flags_open_options_and_canonicalize_outside_platform_and_tests() {
        let dir = TestDir::new("hygiene-ambient-fs");
        dir.write("crates/engine/src/bad_open.rs", "pub fn f() { let _ = std::fs::OpenOptions::new(); }\n");
        dir.write("crates/mcp/src/bad_canon.rs", "pub fn f(p: &std::path::Path) { let _ = std::fs::canonicalize(p); }\n");
        dir.write("crates/format/src/bad_use.rs", "use std::fs::OpenOptions;\npub fn f() { let _ = OpenOptions::new(); }\n");
        dir.write("crates/format-core/src/bad_core_use.rs", "use std::fs::OpenOptions;\npub fn f() { let _ = OpenOptions::new(); }\n");
        dir.write("crates/format-pzfx/src/bad_pzfx_use.rs", "use std::fs::OpenOptions;\npub fn f() { let _ = OpenOptions::new(); }\n");
        dir.write("crates/format-xlsx/src/bad_xlsx_use.rs", "use std::fs::OpenOptions;\npub fn f() { let _ = OpenOptions::new(); }\n");
        dir.write("apps/curvebook/src/bad_app.rs", "pub fn f(p: &std::path::Path) { let _ = std::fs::canonicalize(p); }\n");
        // CB-1143: method and associated-function forms carry no `std::fs::` token.
        dir.write("crates/mcp/src/bad_method.rs", "pub fn f(p: &std::path::Path) { let _ = p\n    .canonicalize ();\n}\n");
        dir.write("crates/engine/src/bad_file_options.rs", "pub fn f() { let _ = std::fs::File::options().write(true); }\n");
        dir.write("crates/format/src/bad_assoc.rs", "use std::path::Path;\npub fn f(p: &Path) { let _ = Some(p).map(Path::canonicalize); }\n");
        // module aliases and glob imports of std::fs must not bypass raw-ambient-fs.
        dir.write("crates/engine/src/bad_fs_alias.rs", "use std::fs as f;\npub fn g() { let _ = f::OpenOptions::new(); }\n");
        dir.write("crates/engine/src/bad_fs_glob.rs", "use std::fs::*;\npub fn g() { let _ = OpenOptions::new(); }\n");
        dir.write(
            "crates/engine/src/ok_field.rs",
            "pub struct S { canonicalize: fn(&str) -> &str }\npub fn f(s: &S) { let _ = (s.canonicalize)(\"x\"); }\n",
        );
        dir.write("crates/platform/src/ok_platform.rs", "pub fn f(p: &std::path::Path) { let _ = std::fs::canonicalize(p); }\n");
        dir.write("xtask/src/ok_xtask.rs", "pub fn f(p: &std::path::Path) { let _ = std::fs::canonicalize(p); }\n");
        dir.write("tools/ok_tool.rs", "pub fn f(p: &std::path::Path) { let _ = std::fs::canonicalize(p); }\n");
        dir.write(
            "crates/engine/src/ok_test.rs",
            "#[cfg(test)] mod t { fn f(p: &std::path::Path) { let _ = std::fs::canonicalize(p); let _ = std::fs::OpenOptions::new(); } }\n",
        );
        dir.write("crates/engine/tests/ok_integ.rs", "fn f(p: &std::path::Path) { let _ = std::fs::canonicalize(p); }\n");
        let hyg = check_source_hygiene(dir.path());
        for expected in [
            "crates/engine/src/bad_open.rs",
            "crates/mcp/src/bad_canon.rs",
            "crates/format/src/bad_use.rs",
            "crates/format-core/src/bad_core_use.rs",
            "crates/format-pzfx/src/bad_pzfx_use.rs",
            "crates/format-xlsx/src/bad_xlsx_use.rs",
            "apps/curvebook/src/bad_app.rs",
            "crates/mcp/src/bad_method.rs",
            "crates/engine/src/bad_file_options.rs",
            "crates/format/src/bad_assoc.rs",
            "crates/engine/src/bad_fs_alias.rs",
            "crates/engine/src/bad_fs_glob.rs",
        ] {
            assert!(hyg.iter().any(|v| v.path == expected && v.rule == "raw-ambient-fs"), "expected raw-ambient-fs for {expected}, got {hyg:?}");
        }
        for allowed in [
            "crates/platform/src/ok_platform.rs",
            "xtask/src/ok_xtask.rs",
            "tools/ok_tool.rs",
            "crates/engine/src/ok_test.rs",
            "crates/engine/tests/ok_integ.rs",
            "crates/engine/src/ok_field.rs",
        ] {
            assert!(!hyg.iter().any(|v| v.path == allowed && v.rule == "raw-ambient-fs"), "unexpected raw-ambient-fs for {allowed}: {hyg:?}");
        }
    }

    #[test]
    fn raw_thread_spawn_flags_prod_and_allows_cfg_test_and_platform() {
        let dir = TestDir::new("hygiene-thread-spawn");
        dir.write("crates/engine/src/bad_std.rs", "pub fn f() { let _ = std::thread::spawn(|| {}); }\n");
        dir.write("crates/engine/src/bad_short.rs", "use std::thread;\npub fn f() { let _ = thread::spawn(|| {}); }\n");
        dir.write("crates/engine/src/bad_use.rs", "use std::thread::{self, spawn};\npub fn f() { let _ = spawn(|| {}); }\n");
        // module aliases and glob imports of std::thread must not bypass raw-thread-spawn.
        dir.write("crates/engine/src/bad_alias.rs", "use std::thread as t;\npub fn f() { let _ = t::spawn(|| {}); }\n");
        dir.write("crates/engine/src/bad_glob.rs", "use std::thread::*;\npub fn f() { let _ = spawn(|| {}); }\n");
        dir.write("crates/engine/src/ok_builder.rs", "pub fn f() { let _ = std::thread::Builder::new().name(\"w\".into()).spawn(|| {}); }\n");
        dir.write("crates/engine/src/ok_test.rs", "#[cfg(test)] mod t { fn f() { let _ = std::thread::spawn(|| {}); } }\n");
        dir.write("crates/platform/src/ok_platform.rs", "pub fn f() { let _ = std::thread::spawn(|| {}); }\n");
        dir.write("crates/engine/tests/ok_integ.rs", "fn f() { let _ = std::thread::spawn(|| {}); }\n");
        let hyg = check_source_hygiene(dir.path());
        for expected in [
            "crates/engine/src/bad_std.rs",
            "crates/engine/src/bad_short.rs",
            "crates/engine/src/bad_use.rs",
            "crates/engine/src/bad_alias.rs",
            "crates/engine/src/bad_glob.rs",
        ] {
            assert!(hyg.iter().any(|v| v.path == expected && v.rule == "raw-thread-spawn"), "expected raw-thread-spawn for {expected}, got {hyg:?}");
        }
        for allowed in [
            "crates/engine/src/ok_builder.rs",
            "crates/engine/src/ok_test.rs",
            "crates/platform/src/ok_platform.rs",
            "crates/engine/tests/ok_integ.rs",
        ] {
            assert!(!hyg.iter().any(|v| v.path == allowed && v.rule == "raw-thread-spawn"), "unexpected raw-thread-spawn for {allowed}: {hyg:?}");
        }
    }

    #[test]
    fn inline_locale_match_flags_prod_ui_and_apps_and_allows_i18n_and_tests() {
        let dir = TestDir::new("hygiene-inline-locale-match");
        dir.write("crates/ui-egui/src/bad_ui.rs", "pub fn f(locale: &str) -> &'static str { match locale { _ => \"\" } }\n");
        dir.write("apps/curvebook/src/bad_app.rs", "pub fn f(locale: &str) -> &'static str { match\n    locale { _ => \"\" } }\n");
        dir.write("crates/ui-egui/src/i18n.rs", "pub fn f(locale: &str) -> &'static str { match locale { _ => \"\" } }\n");
        dir.write("crates/i18n/src/lib.rs", "pub fn f(locale: &str) -> &'static str { match locale { _ => \"\" } }\n");
        dir.write("crates/ui-egui/src/ok_ident.rs", "pub fn f(locale_kind: &str) -> &'static str { match locale_kind { _ => \"\" } }\n");
        dir.write("crates/ui-egui/src/ok_test.rs", "#[cfg(test)] mod t { fn f(locale: &str) { match locale { _ => {} } } }\n");
        dir.write("crates/engine/src/ok_engine.rs", "pub fn f(locale: &str) -> &'static str { match locale { _ => \"\" } }\n");
        let hyg = check_source_hygiene(dir.path());
        for expected in ["crates/ui-egui/src/bad_ui.rs", "apps/curvebook/src/bad_app.rs"] {
            assert!(
                hyg.iter().any(|v| v.path == expected && v.rule == "inline-locale-match" && v.pattern == "match locale"),
                "expected inline-locale-match for {expected}, got {hyg:?}"
            );
        }
        for allowed in [
            "crates/ui-egui/src/i18n.rs",
            "crates/i18n/src/lib.rs",
            "crates/ui-egui/src/ok_ident.rs",
            "crates/ui-egui/src/ok_test.rs",
            "crates/engine/src/ok_engine.rs",
        ] {
            assert!(
                !hyg.iter().any(|v| v.path == allowed && v.rule == "inline-locale-match"),
                "unexpected inline-locale-match for {allowed}: {hyg:?}"
            );
        }
    }

    #[test]
    fn stale_hygiene_baselines_flag_missing_and_cleaned_files_for_all_three_tables() {
        let dir = TestDir::new("hygiene-stale-baselines");
        dir.write("crates/engine/src/active_proc.rs", "pub fn f() { let _ = std::process::Command::new(\"sh\"); }\n");
        dir.write("crates/engine/src/clean_proc.rs", "pub fn f() {}\n");
        dir.write("crates/engine/src/active_fs.rs", "pub fn f(p: &std::path::Path) { let _ = std::fs::canonicalize(p); }\n");
        dir.write("crates/engine/src/clean_fs.rs", "pub fn f() {}\n");
        dir.write("crates/ui-egui/src/active_ui_io.rs", "pub fn f() { let _ = std::fs::write(\"a\", b\"b\"); }\n");
        dir.write("crates/ui-egui/src/clean_ui_io.rs", "pub fn f() {}\n");

        let hyg = check_source_hygiene_with_baselines(
            dir.path(),
            &["crates/engine/src/active_proc.rs", "crates/engine/src/clean_proc.rs", "crates/engine/src/missing_proc.rs"],
            &["crates/engine/src/active_fs.rs", "crates/engine/src/clean_fs.rs", "crates/engine/src/missing_fs.rs"],
            &["crates/ui-egui/src/active_ui_io.rs", "crates/ui-egui/src/clean_ui_io.rs", "crates/ui-egui/src/missing_ui_io.rs"],
        );

        for active in ["crates/engine/src/active_proc.rs", "crates/engine/src/active_fs.rs", "crates/ui-egui/src/active_ui_io.rs"] {
            assert!(!hyg.iter().any(|v| v.path == active), "active baseline file {active} must not be flagged: {hyg:?}");
        }
        for (path, needle) in [
            ("crates/engine/src/clean_proc.rs", "ALLOWED_RAW_PROCESS_BASELINE entry no longer triggers"),
            ("crates/engine/src/missing_proc.rs", "ALLOWED_RAW_PROCESS_BASELINE entry no longer exists"),
            ("crates/engine/src/clean_fs.rs", "ALLOWED_RAW_AMBIENT_FS_BASELINE entry no longer triggers"),
            ("crates/engine/src/missing_fs.rs", "ALLOWED_RAW_AMBIENT_FS_BASELINE entry no longer exists"),
            ("crates/ui-egui/src/clean_ui_io.rs", "ALLOWED_UI_IO_BASELINE entry no longer triggers"),
            ("crates/ui-egui/src/missing_ui_io.rs", "ALLOWED_UI_IO_BASELINE entry no longer exists"),
        ] {
            assert!(
                hyg.iter().any(|v| v.path == path && v.rule == "stale-baseline" && v.pattern.contains(needle)),
                "expected stale-baseline for {path} containing `{needle}`, got {hyg:?}"
            );
        }
    }
}
