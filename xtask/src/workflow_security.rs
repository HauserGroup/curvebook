//! GitHub Actions workflow and composite action YAML security auditor (Check 4 of `xtask telemetry`).
//!
//! Enforces least-privilege `permissions: contents: read`, environment/ref guards on write/secret
//! jobs, SHA-pinned third-party actions, script-injection bans, and download-to-shell bans.

use std::collections::BTreeMap;
use std::path::Path;

use crate::rust_lex::is_ident_byte;
use crate::scan_util::{strip_hash_comment, unquote_scalar, words_has};
use crate::telemetry::{TelemetryViolation, contains_telemetry_term, push_v};

// ---------- Check 4: GitHub Actions workflows & composite actions ----------

/// Map of `<owner/repo[/subpath]>` (lowercased) -> `<40-hex-sha>` (lowercased) -> `[(file, line)]`.
type ActionPinMap = BTreeMap<String, BTreeMap<String, Vec<(String, usize)>>>;

pub(crate) fn check_workflow_security(root: &Path, violations: &mut Vec<TelemetryViolation>) -> Result<usize, String> {
    let workflows = collect_workflow_and_action_files(root)?;
    if workflows.is_empty() {
        push_v(violations, 4, ".github/workflows", 1, "no GitHub Actions workflow files found");
        return Ok(0);
    }
    let mut action_pins = ActionPinMap::new();
    for rel in &workflows {
        let text = std::fs::read_to_string(root.join(rel)).map_err(|e| format!("{rel}: {e}"))?;
        audit_workflow_yaml(rel, &text, !rel.starts_with(".github/actions/"), &mut action_pins, violations);
    }
    check_action_pin_consistency(&action_pins, violations);
    Ok(workflows.len())
}

fn check_action_pin_consistency(action_pins: &ActionPinMap, violations: &mut Vec<TelemetryViolation>) {
    for (action, shas) in action_pins {
        if shas.len() <= 1 {
            continue;
        }
        let mut entries: Vec<(&str, &str, usize)> =
            shas.iter().filter_map(|(sha, locs)| locs.first().map(|(file, line)| (sha.as_str(), file.as_str(), *line))).collect();
        entries.sort_by(|a, b| a.1.cmp(b.1).then_with(|| a.2.cmp(&b.2)).then_with(|| a.0.cmp(b.0)));
        let Some(&(ref_sha, ref_file, ref_line)) = entries.first() else {
            continue;
        };
        for &(other_sha, other_file, other_line) in entries.iter().skip(1) {
            push_v(
                violations,
                4,
                other_file,
                other_line,
                format!("GitHub Action `{action}` is pinned to inconsistent SHA `{other_sha}` (conflicts with `{ref_sha}` in {ref_file}:{ref_line})"),
            );
        }
    }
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
    job_if_block: Option<(usize, usize, String)>,
    step_if_block: Option<(usize, usize, String)>,
    open_gha_expr: Option<(usize, String)>,
    saw_top_permissions: bool,
    top_has_contents_read: bool,
    run_block: Option<(usize, Vec<(usize, String)>)>,
    workflow_secret_refs: Vec<(usize, String)>,
    jobs: Vec<(String, JobSecurity)>,
}

fn current_job_mut(st: &mut WorkflowState) -> Option<&mut JobSecurity> {
    let name = st.current_job.as_deref()?;
    st.jobs.iter_mut().rev().find(|(k, _)| k == name).map(|(_, j)| j)
}

fn flush_job_if_block(st: &mut WorkflowState) {
    if let Some((_, line_no, expr)) = st.job_if_block.take() {
        record_expr_secret_refs(line_no, &expr, st);
        if let Some(job) = current_job_mut(st) {
            job.if_expr = Some(expr);
        }
    }
}

fn flush_step_if_block(st: &mut WorkflowState) {
    if let Some((_, line_no, expr)) = st.step_if_block.take() {
        record_expr_secret_refs(line_no, &expr, st);
    }
}

fn flush_open_gha_expr(st: &mut WorkflowState) {
    if let Some((line_no, expr)) = st.open_gha_expr.take() {
        record_expr_secret_refs(line_no, &expr, st);
    }
}

fn extract_secret_refs_from_expr(expr: &str, out: &mut Vec<String>) {
    let bytes = expr.as_bytes();
    let (mut i, mut in_single_quote) = (0usize, false);
    while let Some(&b) = bytes.get(i) {
        if b == b'\'' {
            if in_single_quote && bytes.get(i + 1) == Some(&b'\'') {
                i += 2;
                continue;
            }
            in_single_quote = !in_single_quote;
            i += 1;
            continue;
        }
        if !in_single_quote
            && bytes.get(i..i + 7).is_some_and(|w| w.eq_ignore_ascii_case(b"secrets"))
            && i.checked_sub(1).and_then(|k| bytes.get(k)).is_none_or(|&prev| !is_ident_byte(prev) && prev != b'.')
            && bytes.get(i + 7).is_none_or(|&next| !is_ident_byte(next))
        {
            let mut j = i + 7;
            while bytes.get(j).is_some_and(u8::is_ascii_whitespace) {
                j += 1;
            }
            if bytes.get(j) == Some(&b'.') {
                j += 1;
                while bytes.get(j).is_some_and(u8::is_ascii_whitespace) {
                    j += 1;
                }
                let name_start = j;
                while bytes.get(j).is_some_and(|b| is_ident_byte(*b)) {
                    j += 1;
                }
                if j > name_start {
                    let name = expr.get(name_start..j).unwrap_or("");
                    if !name.eq_ignore_ascii_case("GITHUB_TOKEN") {
                        out.push(name.to_owned());
                    }
                    i = j;
                    continue;
                }
                out.push(String::from("<dynamic>"));
                i = j;
                continue;
            } else if bytes.get(j) == Some(&b'[') {
                j += 1;
                while bytes.get(j).is_some_and(u8::is_ascii_whitespace) {
                    j += 1;
                }
                if let Some(&q) = bytes.get(j).filter(|&&b| b == b'\'' || b == b'"') {
                    j += 1;
                    let (mut key, mut closed_quote) = (String::new(), false);
                    while let Some(&jb) = bytes.get(j) {
                        if jb == q {
                            if q == b'\'' && bytes.get(j + 1) == Some(&b'\'') {
                                key.push('\'');
                                j += 2;
                                continue;
                            }
                            j += 1;
                            closed_quote = true;
                            break;
                        }
                        if q == b'"'
                            && jb == b'\\'
                            && let Some(&esc) = bytes.get(j + 1)
                        {
                            key.push(char::from(esc));
                            j += 2;
                            continue;
                        }
                        let ch = expr.get(j..).and_then(|s| s.chars().next()).unwrap_or(' ');
                        key.push(ch);
                        j += ch.len_utf8();
                    }
                    while bytes.get(j).is_some_and(u8::is_ascii_whitespace) {
                        j += 1;
                    }
                    if closed_quote && bytes.get(j) == Some(&b']') {
                        j += 1;
                        if !key.eq_ignore_ascii_case("GITHUB_TOKEN") {
                            out.push(if key.is_empty() { String::from("<dynamic>") } else { key });
                        }
                    } else {
                        out.push(String::from("<dynamic>"));
                    }
                    i = j;
                    continue;
                }
                out.push(String::from("<dynamic>"));
                i = j;
                continue;
            }
            // Bare `secrets` context reference (e.g. `toJSON(secrets)`): exposes all secrets.
            out.push(String::from("<dynamic>"));
            i += 7;
            continue;
        }
        i += 1;
    }
}

fn record_expr_secret_refs(line_no: usize, expr: &str, st: &mut WorkflowState) {
    let mut found = Vec::new();
    extract_secret_refs_from_expr(expr, &mut found);
    if !found.is_empty() {
        if let Some(job) = current_job_mut(st) {
            job.secret_refs.extend(found.into_iter().map(|name| (line_no, name)));
        } else {
            st.workflow_secret_refs.extend(found.into_iter().map(|name| (line_no, name)));
        }
    }
}

fn collect_job_secret_refs(line_no: usize, line: &str, st: &mut WorkflowState) {
    let mut pos = 0usize;
    if let Some((start_line, mut acc)) = st.open_gha_expr.take() {
        if let Some(close) = line.find("}}") {
            acc.push(' ');
            acc.push_str(line.get(..close).unwrap_or(line));
            record_expr_secret_refs(start_line, &acc, st);
            pos = close + 2;
        } else {
            acc.push(' ');
            acc.push_str(line);
            st.open_gha_expr = Some((start_line, acc));
            return;
        }
    }
    while let Some(rel_off) = line.get(pos..).and_then(|s| s.find("${{")) {
        let expr_start = pos + rel_off + 3;
        let rest = line.get(expr_start..).unwrap_or("");
        if let Some(close) = rest.find("}}") {
            let expr = rest.get(..close).unwrap_or(rest);
            record_expr_secret_refs(line_no, expr, st);
            pos = expr_start + close + 2;
        } else {
            st.open_gha_expr = Some((line_no, rest.to_owned()));
            return;
        }
    }
}

fn handle_step_if_secret_refs(line_no: usize, indent: usize, code: &str, st: &mut WorkflowState) {
    if st.current_job.is_none() || !st.steps_indent.is_some_and(|s| indent >= s) {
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
    let Some(("if", rhs)) = split_yaml_key(after_dash) else { return };
    let trimmed_rhs = rhs.trim();
    if trimmed_rhs.is_empty() || trimmed_rhs.strip_prefix(['|', '>']).is_some_and(|r| r.chars().all(|c| matches!(c, '-' | '+' | '0'..='9'))) {
        st.step_if_block = Some((key_col, line_no, String::new()));
    } else {
        record_expr_secret_refs(line_no, unquote_scalar(trimmed_rhs), st);
    }
}

fn handle_job_security_metadata(line_no: usize, indent: usize, trimmed: &str, st: &mut WorkflowState) {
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
            st.job_if_block = Some((indent, line_no, String::new()));
        } else {
            let val = unquote_scalar(trimmed_rhs);
            record_expr_secret_refs(line_no, val, st);
            if let Some(job) = current_job_mut(st) {
                job.if_expr = Some(val.to_owned());
            }
        }
    } else if key == "secrets"
        && unquote_scalar(rhs).eq_ignore_ascii_case("inherit")
        && let Some(job) = current_job_mut(st)
    {
        job.secret_refs.push((line_no, String::from("<inherit>")));
    }
}

/// Jobs that use secrets or write permissions, and the protected environment each must run in
/// (job `None` = every such job of the workflow; environment `None` = a `GITHUB_TOKEN`-only write job
/// whose scope is allowlisted in `handle_permissions_line`). Any other secret/write job is a violation (CB-1149).
const PROTECTED_JOB_ENVIRONMENTS: &[(&str, Option<&str>, Option<&str>)] = &[
    (RELEASE_WORKFLOW, None, Some("release")),
    (".github/workflows/search-deploy.yml", Some("deploy"), Some("search-worker")),
    (".github/workflows/pages.yml", Some("deploy"), Some("github-pages")),
    (".github/workflows/ci.yml", Some("prune-caches"), None),
];
const RELEASE_WORKFLOW: &str = ".github/workflows/release.yml";

fn check_secret_job_authority(rel: &str, st: &WorkflowState, violations: &mut Vec<TelemetryViolation>) {
    let kind = if rel == RELEASE_WORKFLOW { "release workflow" } else { "workflow" };
    if st.jobs.is_empty()
        && let Some(&(line, _)) = st.workflow_secret_refs.first()
    {
        push_v(violations, 4, rel, line, format!("{kind} references secrets at workflow level without a protected job environment"));
    }
    for (job_name, job) in &st.jobs {
        let uses_secrets = !job.secret_refs.is_empty() || !st.workflow_secret_refs.is_empty();
        if !job.has_write_permission && !uses_secrets {
            continue;
        }
        let required = PROTECTED_JOB_ENVIRONMENTS.iter().find(|(w, j, _)| *w == rel && j.is_none_or(|j| j == job_name)).map(|e| e.2);
        let found_env = job.environment.as_deref().unwrap_or("<none>");
        match required {
            None => push_v(
                violations,
                4,
                rel,
                job.line,
                format!(
                    "{kind} job `{job_name}` uses secrets or write permissions but has no protected environment in `PROTECTED_JOB_ENVIRONMENTS` (xtask/src/workflow_security.rs)"
                ),
            ),
            Some(None) if uses_secrets => push_v(
                violations,
                4,
                rel,
                job.line,
                format!("{kind} job `{job_name}` may only use `GITHUB_TOKEN`; secrets need a protected environment in `PROTECTED_JOB_ENVIRONMENTS`"),
            ),
            Some(Some(env)) if job.environment.as_deref() != Some(env) => push_v(
                violations,
                4,
                rel,
                job.line,
                format!("{kind} job `{job_name}` uses secrets or write permissions and must declare `environment: {env}` (found `{found_env}`)"),
            ),
            Some(_) => {}
        }
        if rel == RELEASE_WORKFLOW && !job.if_expr.as_deref().is_some_and(has_approved_ref_guard) {
            push_v(
                violations,
                4,
                rel,
                job.line,
                format!(
                    "release workflow job `{job_name}` uses secrets or write permissions without an approved-ref `if:` guard (a top-level `&&` term `needs.<job>.outputs.allow_signing == 'true'`, `needs.<job>.outputs.allow_publish == 'true'`, or `github.ref == 'refs/heads/main'`)"
                ),
            );
        }
    }
}

/// True when a top-level `&&` conjunct of `expr` is a positive approved-ref comparison and no
/// top-level `||` can bypass it (CB-1149).
fn has_approved_ref_guard(expr: &str) -> bool {
    let expr = expr.trim().strip_prefix("${{").and_then(|e| e.strip_suffix("}}")).unwrap_or(expr);
    let bytes = expr.as_bytes();
    let (mut depth, mut quoted, mut start, mut i, mut terms) = (0usize, false, 0usize, 0usize, Vec::new());
    while let Some(&b) = bytes.get(i) {
        match b {
            b'\'' => {
                quoted = !quoted;
                i += 1;
            }
            b'(' if !quoted => {
                depth += 1;
                i += 1;
            }
            b')' if !quoted => {
                let Some(next) = depth.checked_sub(1) else {
                    return false;
                };
                depth = next;
                i += 1;
            }
            b'|' if !quoted && depth == 0 && bytes.get(i + 1) == Some(&b'|') => return false,
            b'&' if !quoted && depth == 0 && bytes.get(i + 1) == Some(&b'&') => {
                terms.push(expr.get(start..i).unwrap_or(""));
                i += 2;
                start = i;
            }
            _ => i += 1,
        }
    }
    if quoted || depth != 0 {
        return false;
    }
    terms.push(expr.get(start..).unwrap_or(""));
    terms.into_iter().any(|t| {
        let t: Vec<&str> = t.split_whitespace().collect();
        match t.as_slice() {
            [lhs, "==", rhs] => {
                let output = lhs.strip_prefix("needs.").and_then(|r| r.split_once(".outputs.")).map(|(_, o)| o);
                (matches!(output, Some("allow_signing" | "allow_publish")) && matches!(*rhs, "'true'" | "\"true\""))
                    || (*lhs == "github.ref" && *rhs == "'refs/heads/main'")
            }
            _ => false,
        }
    })
}

fn split_yaml_key(trimmed: &str) -> Option<(&str, &str)> {
    let (bytes, mut quote, mut i) = (trimmed.as_bytes(), 0u8, 0usize);
    while let Some(&b) = bytes.get(i) {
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

fn check_workflow_uses_sha(rel: &str, line_no: usize, code: &str, action_pins: &mut ActionPinMap, violations: &mut Vec<TelemetryViolation>) {
    let t = code.trim_start();
    if let Some(("uses", rhs)) = split_yaml_key(t.strip_prefix('-').map_or(t, str::trim_start)) {
        let spec = unquote_scalar(rhs.trim_end_matches([',', '}']).trim());
        if spec.starts_with("./") || spec.starts_with("../") {
            return;
        }
        if let Some((action, sha)) = spec.split_once('@')
            && sha.len() == 40
            && sha.bytes().all(|b| b.is_ascii_hexdigit())
        {
            action_pins.entry(action.to_ascii_lowercase()).or_default().entry(sha.to_ascii_lowercase()).or_default().push((rel.to_owned(), line_no));
        } else {
            push_v(violations, 4, rel, line_no, format!("GitHub Action `{spec}` must be pinned to a full 40-character commit SHA"));
        }
    }
}

fn handle_flow_steps_line(
    rel: &str,
    line_no: usize,
    trimmed: &str,
    st: &mut WorkflowState,
    action_pins: &mut ActionPinMap,
    violations: &mut Vec<TelemetryViolation>,
) -> bool {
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
    audit_flow_step_chunk(rel, line_no, slice, st, action_pins, violations);
    true
}

fn audit_flow_step_chunk(
    rel: &str,
    line_no: usize,
    chunk: &str,
    st: &mut WorkflowState,
    action_pins: &mut ActionPinMap,
    violations: &mut Vec<TelemetryViolation>,
) {
    let bytes = chunk.as_bytes();
    let (mut quote, mut seg_start, mut i) = (0u8, (st.flow_step_brace_depth > 0).then_some(0usize), 0usize);
    while let Some(&b) = bytes.get(i) {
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
                    audit_flow_step_entries(rel, line_no, chunk.get(start..i).unwrap_or(""), st, action_pins, violations);
                }
            }
            _ => {}
        }
        i += 1;
    }
    if let Some(start) = seg_start {
        audit_flow_step_entries(rel, line_no, chunk.get(start..).unwrap_or(""), st, action_pins, violations);
    }
}

fn audit_flow_step_entries(
    rel: &str,
    line_no: usize,
    inner: &str,
    st: &mut WorkflowState,
    action_pins: &mut ActionPinMap,
    violations: &mut Vec<TelemetryViolation>,
) {
    for entry in split_yaml_flow_entries(inner) {
        check_workflow_uses_sha(rel, line_no, entry, action_pins, violations);
        if let Some((key, rhs)) = split_yaml_key(entry.trim()) {
            if key == "with"
                && let Some(nested) = rhs.trim().strip_prefix('{').and_then(|s| s.strip_suffix('}'))
            {
                audit_flow_step_entries(rel, line_no, nested, st, action_pins, violations);
            } else if key == "if" {
                let val = unquote_scalar(rhs.trim_end_matches([']', '}', ',']).trim());
                if !val.is_empty() {
                    record_expr_secret_refs(line_no, val, st);
                }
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
    while let Some(&b) = bytes.get(i) {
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

fn audit_workflow_yaml(rel: &str, yaml: &str, require_permissions: bool, action_pins: &mut ActionPinMap, violations: &mut Vec<TelemetryViolation>) {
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
        if let Some((if_col, _, ref mut expr)) = st.job_if_block {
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
        if let Some((if_col, _, ref mut expr)) = st.step_if_block {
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
            flush_step_if_block(&mut st);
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
                flush_open_gha_expr(&mut st);
                (st.job_indent, st.current_job) = (None, None);
            }
        } else if st.in_jobs && !trimmed.starts_with('-') {
            let expected = *st.job_indent.get_or_insert(indent);
            if indent == expected
                && let Some((k, rhs)) = split_yaml_key(trimmed)
                && rhs.is_empty()
                && !k.contains(char::is_whitespace)
            {
                flush_open_gha_expr(&mut st);
                (st.current_job, st.steps_indent, st.job_env_indent) = (Some(k.to_owned()), None, None);
                st.jobs.push((k.to_owned(), JobSecurity { line: line_no, ..JobSecurity::default() }));
            }
        }
        if !trimmed.starts_with('-') && split_yaml_key(trimmed).is_some_and(|(k, _)| k == "steps") {
            st.steps_indent = Some(indent);
        }
        handle_job_security_metadata(line_no, indent, trimmed, &mut st);
        handle_step_if_secret_refs(line_no, indent, code, &mut st);
        collect_job_secret_refs(line_no, code, &mut st);
        if handle_permissions_line(rel, line_no, indent, trimmed, &mut st, violations) {
            continue;
        }
        if handle_flow_steps_line(rel, line_no, trimmed, &mut st, action_pins, violations) {
            continue;
        }
        check_workflow_uses_sha(rel, line_no, code, action_pins, violations);
        check_run_directive(rel, line_no, indent, code, &mut st, violations);
    }
    flush_run_block(rel, &mut st, violations);
    flush_job_if_block(&mut st);
    flush_step_if_block(&mut st);
    flush_open_gha_expr(&mut st);
    check_secret_job_authority(rel, &st, violations);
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
    let Some(&(first_ln, _)) = lines.first() else { return };
    let (mut logical_ln, mut logical_cmd) = (first_ln, String::new());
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
                if h.checked_sub(1).and_then(|k| bytes.get(k)).is_none_or(|&b| !is_ident_byte(b) && (!forbid_dot_left || b != b'.'))
                    && bytes.get(e).is_none_or(|&b| !is_ident_byte(b))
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

pub(crate) fn collect_workflow_and_action_files(root: &Path) -> Result<Vec<String>, String> {
    let mut out = crate::workflows::collect_workflow_files(root)?;
    out.extend(crate::workflows::collect_action_files(root)?);
    out.sort();
    out.dedup();
    Ok(out)
}

fn leading_spaces(s: &str) -> usize {
    s.bytes().take_while(|&b| b == b' ').count()
}

#[cfg(test)]
mod tests {
    use super::check_workflow_security;
    use crate::scan_util::test_support::TestDir;

    const SHA_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const SHA_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

    #[test]
    fn consistent_action_sha_pins_across_workflows_and_actions_pass() {
        let dir = TestDir::new("wf-sha-consistent");
        dir.write(
            ".github/workflows/ci.yml",
            &format!(
                "name: CI\non: [push]\npermissions:\n  contents: read\njobs:\n  b:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/checkout@{SHA_A}\n      - uses: actions/cache/restore@{SHA_B}\n      - uses: ./.github/actions/setup\n"
            ),
        );
        dir.write(
            ".github/workflows/release.yml",
            &format!(
                "name: Release\non: [push]\npermissions:\n  contents: read\njobs:\n  b:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: Actions/Checkout@{}\n      - uses: actions/cache/save@{SHA_A}\n",
                SHA_A.to_ascii_uppercase()
            ),
        );
        dir.write(
            ".github/actions/setup/action.yml",
            &format!("name: Setup\nruns:\n  using: composite\n  steps:\n    - uses: actions/checkout@{SHA_A}\n"),
        );

        let mut violations = Vec::new();
        let count = check_workflow_security(dir.path(), &mut violations).expect("workflow security scan should succeed");
        assert_eq!(count, 3);
        assert!(violations.is_empty(), "consistent SHA pins should pass: {violations:?}");
    }

    #[test]
    fn drifted_action_sha_pins_across_workflows_and_composite_actions_are_flagged() {
        let dir = TestDir::new("wf-sha-drifted");
        dir.write(
            ".github/workflows/a.yml",
            &format!(
                "name: A\non: [push]\npermissions:\n  contents: read\njobs:\n  b:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/checkout@{SHA_A}\n      - uses: actions/cache/restore@{SHA_A}\n"
            ),
        );
        dir.write(
            ".github/workflows/b.yml",
            &format!(
                "name: B\non: [push]\npermissions:\n  contents: read\njobs:\n  b:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/checkout@{SHA_B}\n"
            ),
        );
        dir.write(
            ".github/actions/setup/action.yml",
            &format!("name: Setup\nruns:\n  using: composite\n  steps:\n    - uses: actions/cache/restore@{SHA_B}\n"),
        );

        let mut violations = Vec::new();
        let count = check_workflow_security(dir.path(), &mut violations).expect("workflow security scan should succeed");
        assert_eq!(count, 3);
        assert!(
            violations.iter().any(|v| v.check == 4
                && v.path == ".github/workflows/b.yml"
                && v.detail.contains("actions/checkout")
                && v.detail.contains("inconsistent SHA")),
            "expected checkout SHA drift violation: {violations:?}"
        );
        assert!(
            violations.iter().any(|v| {
                v.check == 4
                    && v.path == ".github/workflows/a.yml"
                    && v.detail.contains("actions/cache/restore")
                    && v.detail.contains("inconsistent SHA")
            }),
            "expected cache/restore SHA drift violation: {violations:?}"
        );
    }

    #[test]
    fn flush_job_if_block_commits_multiline_if_expression_to_current_job() {
        use super::{JobSecurity, WorkflowState, flush_job_if_block};

        let mut st = WorkflowState {
            current_job: Some(String::from("publish")),
            job_if_block: Some((4, 10, String::from("needs.git-sources.outputs.allow_publish == 'true'"))),
            jobs: vec![(String::from("publish"), JobSecurity { line: 10, ..JobSecurity::default() })],
            ..WorkflowState::default()
        };
        flush_job_if_block(&mut st);
        assert!(st.job_if_block.is_none());
        assert_eq!(st.jobs[0].1.if_expr.as_deref(), Some("needs.git-sources.outputs.allow_publish == 'true'"));

        // Also verify end-to-end via check_workflow_security when `if: >-` ends at EOF.
        let dir = TestDir::new("wf-multiline-if-eof");
        dir.write(
            ".github/workflows/release.yml",
            concat!(
                "name: Release\npermissions:\n  contents: read\njobs:\n",
                "  publish:\n",
                "    environment: release\n",
                "    permissions:\n",
                "      contents: write\n",
                "    runs-on: ubuntu-latest\n",
                "    steps:\n",
                "      - run: echo publish\n",
                "    if: >-\n",
                "      needs.git-sources.outputs.allow_publish == 'true'\n",
            ),
        );
        let mut violations = Vec::new();
        check_workflow_security(dir.path(), &mut violations).unwrap();
        assert!(violations.is_empty(), "EOF multiline `if:` block should satisfy approved-ref guard: {violations:?}");
    }

    #[test]
    fn ref_guard_rejects_top_level_or_and_catches_all_secret_forms() {
        use super::has_approved_ref_guard;

        // top-level `||` must invalidate an otherwise-valid `&&` ref conjunct.
        for bad_guard in [
            "true || foo && github.ref == 'refs/heads/main'",
            "github.ref == 'refs/heads/main' && foo || true",
            "always() || needs.git-sources.outputs.allow_publish == 'true' && true",
            "(github.ref == 'refs/heads/main')) || true",
        ] {
            assert!(!has_approved_ref_guard(bad_guard), "top-level `||` must be rejected: `{bad_guard}`");
        }
        // Parenthesized `||` inside a conjunct remains valid when paired with an approved ref conjunct.
        assert!(has_approved_ref_guard(
            "needs.git-sources.outputs.allow_signing == 'true' && (github.ref_type == 'tag' || github.ref == 'refs/heads/main')"
        ));
        assert!(has_approved_ref_guard("github.ref == 'refs/heads/main' && env.NOTE == 'a||b'"));

        // bracket notation, multi-line `${{ }}`, bare `if: secrets.*`, step `if:`, and `secrets: inherit`.
        for (label, body) in [
            (
                "bracket-single",
                "name: W\npermissions:\n  contents: read\njobs:\n  deploy:\n    runs-on: ubuntu-latest\n    steps:\n      - env:\n          T: ${{ secrets['DEPLOY_TOKEN'] }}\n        run: echo x\n",
            ),
            (
                "bracket-upper-dynamic",
                "name: W\npermissions:\n  contents: read\njobs:\n  deploy:\n    runs-on: ubuntu-latest\n    steps:\n      - env:\n          T: ${{ SECRETS[matrix.key] }}\n        run: echo x\n",
            ),
            (
                "bracket-compound-github-token",
                "name: W\npermissions:\n  contents: read\njobs:\n  deploy:\n    runs-on: ubuntu-latest\n    steps:\n      - env:\n          T: ${{ secrets['GITHUB_TOKEN' && 'DEPLOY_TOKEN'] }}\n        run: echo x\n",
            ),
            (
                "multiline-expr",
                "name: W\npermissions:\n  contents: read\njobs:\n  deploy:\n    runs-on: ubuntu-latest\n    steps:\n      - run: |\n          echo \"${{\n            secrets.DEPLOY_TOKEN\n          }}\"\n",
            ),
            (
                "bare-job-if",
                "name: W\npermissions:\n  contents: read\njobs:\n  deploy:\n    if: secrets.DEPLOY_TOKEN != ''\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo x\n",
            ),
            (
                "bare-step-if-bracket",
                "name: W\npermissions:\n  contents: read\njobs:\n  deploy:\n    runs-on: ubuntu-latest\n    steps:\n      - if: secrets['DEPLOY_TOKEN'] != ''\n        run: echo x\n",
            ),
            (
                "secrets-inherit",
                "name: W\npermissions:\n  contents: read\njobs:\n  deploy:\n    uses: ./.github/workflows/sub.yml\n    secrets: inherit\n",
            ),
            (
                "bare-tojson-secrets",
                "name: W\npermissions:\n  contents: read\njobs:\n  deploy:\n    runs-on: ubuntu-latest\n    steps:\n      - env:\n          T: ${{ toJSON(secrets) }}\n        run: echo x\n",
            ),
            (
                "workflow-level-env",
                "name: W\npermissions:\n  contents: read\nenv:\n  T: ${{ secrets.DEPLOY }}\njobs:\n  deploy:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo x\n",
            ),
        ] {
            let dir = TestDir::new(&format!("wf-sec-{label}"));
            dir.write(".github/workflows/ci.yml", body);
            let mut violations = Vec::new();
            check_workflow_security(dir.path(), &mut violations).unwrap();
            assert!(
                violations.iter().any(|v| v.check == 4 && v.detail.contains("PROTECTED_JOB_ENVIRONMENTS")),
                "{label}: expected secret authority violation, got {violations:?}"
            );
        }

        // Bracket-indexed GITHUB_TOKEN remains allowed without protected environment.
        let ok = TestDir::new("wf-sec-gh-token-ok");
        ok.write(
            ".github/workflows/ci.yml",
            "name: W\npermissions:\n  contents: read\njobs:\n  build:\n    if: secrets['GITHUB_TOKEN'] != ''\n    runs-on: ubuntu-latest\n    steps:\n      - env:\n          T: ${{ secrets['GITHUB_TOKEN'] }}\n        run: echo ok\n",
        );
        let mut violations = Vec::new();
        check_workflow_security(ok.path(), &mut violations).unwrap();
        assert!(violations.is_empty(), "GITHUB_TOKEN bracket ref should be allowed: {violations:?}");
    }
}
