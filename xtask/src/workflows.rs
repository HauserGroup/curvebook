//! `cargo xtask workflows`: lint GitHub Actions workflows with `actionlint` (using
//! `.github/actionlint.yaml`) and tracked/hook shell scripts with `shellcheck` (`R0.6`).

use std::ffi::OsStr;
use std::path::Path;
use std::time::Duration;

use crate::scan_util::{collect_files_no_symlinks, has_ext_ci, read_dir_paths_sorted, rel_slash_lossy, strip_hash_comment, walk_rel_files};

const ACTIONLINT_CONFIG: &str = ".github/actionlint.yaml";
const REQUIRE_WORKFLOW_LINT_ENV: &str = "CURVEBOOK_REQUIRE_WORKFLOW_LINT";

#[must_use]
pub fn parse_ci_env_value(raw: Option<&OsStr>) -> bool {
    raw.is_some_and(|v| !matches!(v.to_string_lossy().trim().to_ascii_lowercase().as_str(), "" | "0" | "false" | "no" | "off"))
}

#[must_use]
pub(crate) fn is_ci_env() -> bool {
    parse_ci_env_value(std::env::var_os("CI").as_deref())
}

pub fn run(root: &Path, args: &[String]) -> Result<(), String> {
    if !args.is_empty() {
        return Err(format!("usage: cargo xtask workflows (unexpected args: `{}`)", args.join(" ")));
    }
    if !root.join(ACTIONLINT_CONFIG).is_file() {
        return Err(format!("missing `{ACTIONLINT_CONFIG}` in {}", root.display()));
    }
    let workflows = collect_workflow_files(root)?;
    if workflows.is_empty() {
        return Err(format!("no `.yml`/`.yaml` workflows found in `{}/.github/workflows`", root.display()));
    }
    check_workflows_offline_yaml(root, &workflows)?;
    let actions = collect_action_files(root)?;
    check_action_files_offline_yaml(root, &actions)?;
    check_toolchain_pins(root, &workflows, &actions)?;
    check_pr_trigger_scoping(root, &workflows)?;

    let shell_scripts = collect_shell_scripts(root)?;
    let in_ci = is_ci_env();
    let require_lint = in_ci || parse_ci_env_value(std::env::var_os(REQUIRE_WORKFLOW_LINT_ENV).as_deref());
    let actionlint_ran =
        run_linter_if_installed(root, "actionlint", "actionlint", &["-config-file", ACTIONLINT_CONFIG], &workflows, in_ci, require_lint)?;
    let shellcheck_ran =
        !shell_scripts.is_empty() && run_linter_if_installed(root, "shellcheck", "shellcheck -x", &["-x"], &shell_scripts, in_ci, require_lint)?;
    report_lint_outcome(actionlint_ran, shellcheck_ran, workflows.len(), shell_scripts.len())
}

fn report_lint_outcome(actionlint_ran: bool, shellcheck_ran: bool, workflow_count: usize, shell_script_count: usize) -> Result<(), String> {
    let shellcheck_ok = shellcheck_ran || shell_script_count == 0;
    if actionlint_ran && shellcheck_ok {
        println!("workflows: actionlint ({workflow_count} workflow files) and shellcheck ({shell_script_count} shell scripts) passed");
        Ok(())
    } else if !actionlint_ran && !shellcheck_ok {
        Err(String::from(
            "neither `actionlint` nor `shellcheck` is installed in PATH; cannot verify workflows/scripts (offline YAML check passed, both required when CI=true)",
        ))
    } else if !actionlint_ran {
        Err(String::from("`actionlint` is not installed in PATH; cannot skip workflow linting silently (install `actionlint`)"))
    } else {
        Err(String::from(
            "`shellcheck` is not installed in PATH while `actionlint` ran; cannot skip shell script linting silently (install `shellcheck`)",
        ))
    }
}

pub fn check_workflows_offline_yaml(root: &Path, workflows: &[String]) -> Result<(), String> {
    workflows.iter().try_for_each(|rel| check_yaml_file_offline(root, rel, true))
}

pub fn check_action_files_offline_yaml(root: &Path, actions: &[String]) -> Result<(), String> {
    actions.iter().try_for_each(|rel| check_yaml_file_offline(root, rel, false))
}

pub fn check_toolchain_pins(root: &Path, workflows: &[String], actions: &[String]) -> Result<(), String> {
    let tc_path = root.join("rust-toolchain.toml");
    if !tc_path.is_file() {
        return Ok(());
    }
    let tc_text = std::fs::read_to_string(&tc_path).map_err(|e| format!("rust-toolchain.toml: {e}"))?;
    let pinned = tc_text
        .lines()
        .find_map(|l| l.trim().strip_prefix("channel").and_then(|r| r.trim_start().strip_prefix('=')).map(|r| r.trim().trim_matches('"')))
        .filter(|s| !s.is_empty())
        .ok_or_else(|| String::from("rust-toolchain.toml: missing `channel = \"...\"`"))?;
    for rel in workflows.iter().chain(actions.iter()) {
        let text = std::fs::read_to_string(root.join(rel)).map_err(|e| format!("{rel}: {e}"))?;
        for (idx, line) in text.lines().enumerate() {
            let trimmed = strip_hash_comment(line, true).trim();
            if let Some(val) = trimmed.strip_prefix("toolchain:") {
                let v = val.trim().trim_matches(|c| c == '\'' || c == '"');
                if !v.is_empty() && !v.contains("${{") && v != "nightly" && v != "stable" && v != "beta" {
                    return Err(format!(
                        "{}:{}: hardcoded Rust toolchain `{v}` (rust-toolchain.toml pins `{pinned}`); use `./.github/actions/rust-toolchain` instead",
                        rel,
                        idx + 1
                    ));
                }
            }
            for rest in trimmed.split("--default-toolchain").skip(1) {
                if !rest.starts_with('=') && !rest.starts_with(char::is_whitespace) {
                    continue;
                }
                let after_eq = rest.strip_prefix('=').unwrap_or(rest);
                let tok = after_eq.split_whitespace().next().unwrap_or("").trim_matches(|c| c == '\'' || c == '"');
                if !tok.is_empty() && !tok.starts_with('$') && !tok.contains("${{") && tok != "nightly" {
                    return Err(format!(
                        "{}:{}: hardcoded `--default-toolchain {tok}` (rust-toolchain.toml pins `{pinned}`); derive it from `rust-toolchain.toml` instead",
                        rel,
                        idx + 1
                    ));
                }
            }
        }
    }
    Ok(())
}

/// Parsed policy check over all PR-triggered workflows (CB-1285 / CB-1373):
/// standard `pull_request` workflows must scope `branches` to `main`, subscribe to the standard
/// non-label activity set `{opened, synchronize, reopened, ready_for_review}` (regardless of
/// YAML inline vs block list formatting or element order), and gate every root job on
/// `github.event.pull_request.draft == false` (ignoring comments). Opt-in label-gated workflows
/// (`types` containing `labeled`) are exempt from draft/branch scoping but must reference a label
/// guard in at least one job `if:`.
pub fn check_pr_trigger_scoping(root: &Path, workflows: &[String]) -> Result<(), String> {
    for rel in workflows {
        let text = std::fs::read_to_string(root.join(rel)).map_err(|e| format!("{rel}: {e}"))?;
        check_pr_trigger_scoping_source(rel, &text)?;
    }
    Ok(())
}

fn check_pr_trigger_scoping_source(rel: &str, text: &str) -> Result<(), String> {
    let lines: Vec<(usize, &str)> = text
        .lines()
        .map(|raw| {
            let clean = strip_hash_comment(raw, true).trim_end();
            let indent = clean.bytes().take_while(|&b| b == b' ').count();
            (indent, clean.trim())
        })
        .collect();

    let Some(pr) = parse_pull_request_trigger(&lines) else {
        return Ok(());
    };
    let jobs = parse_workflow_jobs(&lines);
    if pr.types.iter().any(|t| t == "labeled") {
        let has_label_guard =
            jobs.iter().any(|j| j.if_expr.as_deref().is_some_and(|expr| expr.contains("label.name") || expr.contains("pull_request.labels")));
        if !has_label_guard {
            return Err(format!("{rel}: `pull_request` subscribes to `labeled` without any job `if:` gating on a label"));
        }
        return Ok(());
    }

    if !pr.branches.iter().any(|b| b == "main") {
        return Err(format!("{rel}: standard `pull_request` trigger must scope `branches` to `main` (found {:?})", pr.branches));
    }
    let expected_types: std::collections::BTreeSet<&str> = ["opened", "synchronize", "reopened", "ready_for_review"].into_iter().collect();
    let actual_types: std::collections::BTreeSet<&str> = pr.types.iter().map(String::as_str).collect();
    if actual_types != expected_types {
        return Err(format!(
            "{rel}: standard `pull_request` trigger must declare `types` = {{opened, synchronize, reopened, ready_for_review}} (found {:?})",
            pr.types
        ));
    }
    let root_jobs: Vec<&ParsedJob> = jobs.iter().filter(|j| !j.has_needs).collect();
    if root_jobs.is_empty() {
        return Err(format!("{rel}: workflow with `pull_request` trigger has no root jobs"));
    }
    for job in root_jobs {
        let expr = job.if_expr.as_deref().unwrap_or("");
        let skips_draft = expr.contains("github.event.pull_request.draft == false");
        let excludes_pr = expr.contains("github.event_name == 'push'")
            || expr.contains("github.event_name == 'schedule'")
            || expr.contains("github.event_name == 'workflow_dispatch'");
        if !skips_draft && !excludes_pr {
            return Err(format!(
                "{rel}: root job `{}` in `pull_request` workflow must skip draft PRs (`github.event.pull_request.draft == false`)",
                job.name
            ));
        }
    }
    Ok(())
}

struct ParsedPrTrigger {
    branches: Vec<String>,
    types: Vec<String>,
}

struct ParsedJob {
    name: String,
    has_needs: bool,
    if_expr: Option<String>,
}

fn unquote_yaml_scalar(s: &str) -> String {
    let t = s.trim();
    t.strip_prefix('"').and_then(|r| r.strip_suffix('"')).or_else(|| t.strip_prefix('\'').and_then(|r| r.strip_suffix('\''))).unwrap_or(t).to_owned()
}

fn parse_yaml_string_list(lines: &[(usize, &str)], key_idx: usize, key_indent: usize, inline_val: &str) -> Vec<String> {
    let v = inline_val.trim();
    if let Some(inner) = v.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        return inner.split(',').map(unquote_yaml_scalar).filter(|s| !s.is_empty()).collect();
    }
    if !v.is_empty() {
        return vec![unquote_yaml_scalar(v)];
    }
    let mut items = Vec::new();
    for &(indent, text) in lines.iter().skip(key_idx + 1) {
        if text.is_empty() {
            continue;
        }
        if indent <= key_indent {
            break;
        }
        if let Some(rest) = text.strip_prefix("- ") {
            let item = unquote_yaml_scalar(rest);
            if !item.is_empty() {
                items.push(item);
            }
        }
    }
    items
}

fn parse_pull_request_trigger(lines: &[(usize, &str)]) -> Option<ParsedPrTrigger> {
    let on_idx = lines.iter().position(|&(ind, t)| {
        ind == 0 && (t == "on:" || t.starts_with("on: ") || t == "'on':" || t.starts_with("'on': ") || t == "\"on\":" || t.starts_with("\"on\": "))
    })?;
    let on_val = lines[on_idx].1.split_once(':').map_or("", |(_, r)| r.trim());
    if !on_val.is_empty() {
        let triggers = parse_yaml_string_list(lines, on_idx, 0, on_val);
        return triggers.iter().any(|t| t == "pull_request").then_some(ParsedPrTrigger { branches: Vec::new(), types: Vec::new() });
    }
    let mut pr_idx = None;
    let mut pr_indent = 0usize;
    for (idx, &(indent, text)) in lines.iter().enumerate().skip(on_idx + 1) {
        if text.is_empty() {
            continue;
        }
        if indent == 0 {
            break;
        }
        if let Some(rest) = text.strip_prefix("- ") {
            if unquote_yaml_scalar(rest) == "pull_request" {
                return Some(ParsedPrTrigger { branches: Vec::new(), types: Vec::new() });
            }
            continue;
        }
        if text == "pull_request:" || text.starts_with("pull_request:") {
            pr_idx = Some(idx);
            pr_indent = indent;
            break;
        }
    }
    let pr_idx = pr_idx?;
    let (mut branches, mut types) = (Vec::new(), Vec::new());
    for (idx, &(indent, text)) in lines.iter().enumerate().skip(pr_idx + 1) {
        if text.is_empty() {
            continue;
        }
        if indent <= pr_indent {
            break;
        }
        if let Some(rest) = text.strip_prefix("branches:") {
            branches = parse_yaml_string_list(lines, idx, indent, rest);
        } else if let Some(rest) = text.strip_prefix("types:") {
            types = parse_yaml_string_list(lines, idx, indent, rest);
        }
    }
    Some(ParsedPrTrigger { branches, types })
}

fn parse_workflow_jobs(lines: &[(usize, &str)]) -> Vec<ParsedJob> {
    let Some(jobs_idx) = lines.iter().position(|&(ind, t)| ind == 0 && t == "jobs:") else {
        return Vec::new();
    };
    let mut jobs: Vec<ParsedJob> = Vec::new();
    let mut job_indent: Option<usize> = None;
    let mut idx = jobs_idx + 1;
    while idx < lines.len() {
        let (indent, text) = lines[idx];
        if text.is_empty() {
            idx += 1;
            continue;
        }
        if indent == 0 {
            break;
        }
        let target_indent = *job_indent.get_or_insert(indent);
        if indent == target_indent
            && let Some(name) = text.strip_suffix(':')
        {
            jobs.push(ParsedJob { name: name.trim().to_owned(), has_needs: false, if_expr: None });
            idx += 1;
            continue;
        }
        if indent > target_indent
            && let Some(cur) = jobs.last_mut()
            && indent == target_indent + 2
        {
            if text.starts_with("needs:") {
                cur.has_needs = true;
            } else if let Some(raw_if) = text.strip_prefix("if:") {
                let trimmed = raw_if.trim();
                if matches!(trimmed, ">" | ">-" | "|" | "|-") {
                    let mut buf = Vec::new();
                    let mut j = idx + 1;
                    while j < lines.len() {
                        let (bi, bt) = lines[j];
                        if bt.is_empty() {
                            j += 1;
                            continue;
                        }
                        if bi <= indent {
                            break;
                        }
                        buf.push(bt);
                        j += 1;
                    }
                    cur.if_expr = Some(buf.join(" "));
                    idx = j;
                    continue;
                } else {
                    cur.if_expr = Some(trimmed.to_owned());
                }
            }
        }
        idx += 1;
    }
    jobs
}

fn check_yaml_file_offline(root: &Path, rel: &str, require_workflow_keys: bool) -> Result<(), String> {
    let text = std::fs::read_to_string(root.join(rel)).map_err(|e| format!("{rel}: {e}"))?;
    if text.trim().is_empty() {
        return Err(format!("{rel}: workflow YAML file is empty"));
    }
    let (mut has_jobs, mut has_on, mut open_expr_line) = (false, false, None::<usize>);
    for (idx, line) in text.lines().enumerate() {
        let line_no = idx + 1;
        if line.trim_start_matches(' ').starts_with('\t') {
            return Err(format!("{rel}:{line_no}: YAML indentation cannot use tab characters"));
        }
        let t = line.trim();
        has_jobs |= t.starts_with("jobs:");
        has_on |= t.starts_with("on:") || t.starts_with("'on':") || t.starts_with("\"on\":");
        let mut rest = line;
        while !rest.is_empty() {
            if let Some(open_line) = open_expr_line {
                if let Some((inside, after)) = rest.split_once("}}") {
                    if inside.contains("${{") {
                        return Err(format!("{rel}:{open_line}: unclosed GitHub Actions expression `${{{{`"));
                    }
                    open_expr_line = None;
                    rest = after;
                } else {
                    if rest.contains("${{") {
                        return Err(format!("{rel}:{open_line}: unclosed GitHub Actions expression `${{{{`"));
                    }
                    break;
                }
            } else if let Some((_, after)) = rest.split_once("${{") {
                open_expr_line = Some(line_no);
                rest = after;
            } else {
                break;
            }
        }
    }
    if let Some(open_line) = open_expr_line {
        return Err(format!("{rel}:{open_line}: unclosed GitHub Actions expression `${{{{`"));
    }
    if require_workflow_keys && (!has_on || !has_jobs) {
        return Err(format!("{rel}: workflow YAML must declare `on:` and `jobs:` keys"));
    }
    Ok(())
}

fn checked_github_subdir(root: &Path, rel: &str) -> Result<Option<std::path::PathBuf>, String> {
    let dir = root.join(rel);
    match std::fs::symlink_metadata(&dir) {
        Ok(m) if m.file_type().is_symlink() => Err(format!("{rel}: symlink directory is forbidden")),
        Ok(m) if m.is_dir() => Ok(Some(dir)),
        Ok(_) => Err(format!("{rel}: expected directory")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("stat {rel}: {e}")),
    }
}

pub fn collect_workflow_files(root: &Path) -> Result<Vec<String>, String> {
    let Some(dir) = checked_github_subdir(root, ".github/workflows")? else { return Ok(Vec::new()) };
    let mut out = Vec::new();
    for path in read_dir_paths_sorted(&dir)? {
        let meta = std::fs::symlink_metadata(&path).map_err(|e| format!("stat {}: {e}", path.display()))?;
        if meta.file_type().is_symlink() {
            return Err(format!("{}: symlink is forbidden inside `.github/workflows`", rel_slash_lossy(root, &path)));
        }
        if meta.is_file() && has_ext_ci(&path, &["yml", "yaml"]) {
            out.push(rel_slash_lossy(root, &path));
        }
    }
    out.sort();
    Ok(out)
}

pub fn collect_action_files(root: &Path) -> Result<Vec<String>, String> {
    let Some(dir) = checked_github_subdir(root, ".github/actions")? else { return Ok(Vec::new()) };
    let mut all = Vec::new();
    collect_files_no_symlinks(root, &dir, "symlink is forbidden inside `.github/actions`", &mut all)?;
    all.retain(|p| has_ext_ci(Path::new(p), &["yml", "yaml"]));
    all.sort();
    Ok(all)
}

pub fn collect_shell_scripts(root: &Path) -> Result<Vec<String>, String> {
    let mut rels = if root.join(".git").exists() && has_tool("git") {
        crate::repo_files(root)?.into_iter().filter(|rel| is_shell_or_hook_rel(rel)).collect()
    } else {
        let mut all = Vec::new();
        walk_rel_files(
            root,
            root,
            &|p| {
                p.file_name().is_some_and(|n| {
                    let s = n.to_string_lossy();
                    matches!(s.as_ref(), "target" | "dist" | "corpus" | ".git") || (s.starts_with('.') && s != ".githooks" && s != ".github")
                })
            },
            &|p| is_shell_or_hook_rel(&rel_slash_lossy(root, p)),
            &mut all,
        )?;
        all
    };
    rels.sort();
    rels.dedup();
    Ok(rels)
}

fn is_shell_or_hook_rel(rel: &str) -> bool {
    rel.to_ascii_lowercase().ends_with(".sh")
        || rel.strip_prefix(".githooks/").is_some_and(|r| !r.is_empty() && !r.ends_with(".sample") && !r.eq_ignore_ascii_case("README.md"))
}

fn has_tool(bin: &str) -> bool {
    crate::dev_tool_command(bin)
        .arg("--version")
        .wall_timeout(Duration::from_secs(15))
        .idle_timeout(Duration::from_secs(10))
        .run()
        .is_ok_and(|o| o.success)
}

fn run_linter_if_installed(
    root: &Path,
    bin: &str,
    label: &str,
    pre_args: &[&str],
    files: &[String],
    in_ci: bool,
    require_lint: bool,
) -> Result<bool, String> {
    if !has_tool(bin) {
        if in_ci {
            return Err(format!("`{bin}` is not installed in PATH (required when CI=true)"));
        }
        if require_lint {
            return Err(format!("`{bin}` is not installed in PATH (required when {REQUIRE_WORKFLOW_LINT_ENV}=1)"));
        }
        return Ok(false);
    }
    let out = crate::dev_tool_command(bin)
        .current_dir(root)
        .args(pre_args.iter().copied())
        .arg("--")
        .args(files.iter().map(String::as_str))
        .wall_timeout(Duration::from_secs(120))
        .idle_timeout(Duration::from_secs(60))
        .run()
        .map_err(|e| format!("{bin}: {e}"))?;
    if !out.success {
        return Err(format!(
            "`{label}` failed ({:?}):\n{}",
            out.status_code,
            format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)).trim()
        ));
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    use super::*;
    use crate::scan_util::test_support::TestDir;

    #[test]
    fn discovery_ci_env_yaml_checks_and_symlinks() {
        assert!(!parse_ci_env_value(None));
        for f in ["", "false", "FALSE", "0", "no", "off"] {
            assert!(!parse_ci_env_value(Some(OsStr::new(f))), "{f}");
        }
        for t in ["true", "1"] {
            assert!(parse_ci_env_value(Some(OsStr::new(t))), "{t}");
        }

        let dir = TestDir::new("wf-all");
        assert!(run(dir.path(), &[String::from("--bogus")]).unwrap_err().contains("usage: cargo xtask workflows"));
        assert!(run(dir.path(), &[]).unwrap_err().contains(".github/actionlint.yaml"));
        for (rel, body) in [
            (".github/actionlint.yaml", "config-variables: null\n"),
            (".github/workflows/b.yaml", "name: B\non: push\njobs:\n  j:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo b\n"),
            (
                ".github/workflows/a.yml",
                "name: A\non:\n  push:\n    branches: [main]\npermissions:\n  contents: read\njobs:\n  check:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo ok\n",
            ),
            (".github/workflows/notes.txt", "ignored\n"),
            ("packaging/macos/verify.sh", "#!/usr/bin/env bash\nset -euo pipefail\n"),
            (".githooks/pre-commit", "#!/usr/bin/env sh\nset -eu\n"),
        ] {
            dir.write(rel, body);
        }
        assert_eq!(collect_workflow_files(dir.path()).unwrap(), vec![".github/workflows/a.yml", ".github/workflows/b.yaml"]);
        assert_eq!(collect_shell_scripts(dir.path()).unwrap(), vec![".githooks/pre-commit", "packaging/macos/verify.sh"]);
        for (body, needle) in [
            ("name: IndentedTab\non:\n  \tbad: true\njobs:\n  a:\n", "tab"),
            ("name: Unclosed2\non: push\njobs:\n  a:\n    name: ${{ a }} ${{ b\n", "unclosed GitHub Actions expression"),
        ] {
            dir.write(".github/workflows/a.yml", body);
            assert!(check_workflows_offline_yaml(dir.path(), &[String::from(".github/workflows/a.yml")]).unwrap_err().contains(needle));
        }
        dir.write(".github/actions/setup/action.yml", "name: Setup\nruns:\n  using: composite\n  steps:\n    - run: echo ${{ a }} ${{ unclosed\n");
        let actions = collect_action_files(dir.path()).unwrap();
        assert_eq!(actions, vec![".github/actions/setup/action.yml"]);
        assert!(check_action_files_offline_yaml(dir.path(), &actions).unwrap_err().contains("unclosed GitHub Actions expression"));

        dir.write("rust-toolchain.toml", "[toolchain]\nchannel = \"1.99.1\"\n");
        dir.write(
            ".github/workflows/a.yml",
            "name: A\non: push\njobs:\n  a:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: ./.github/actions/rust-toolchain\n",
        );
        dir.write(".github/actions/setup/action.yml", "name: Setup\nruns:\n  using: composite\n  steps:\n    - uses: dtolnay/rust-toolchain@abc\n      with:\n        toolchain: ${{ steps.read.outputs.channel }}\n");
        assert!(check_toolchain_pins(dir.path(), &[String::from(".github/workflows/a.yml")], &actions).is_ok());
        dir.write(
            ".github/workflows/a.yml",
            "name: A\non: push\njobs:\n  a:\n    runs-on: ubuntu-latest\n    steps:\n      - with:\n          toolchain: \"1.99.1\"\n",
        );
        assert!(
            check_toolchain_pins(dir.path(), &[String::from(".github/workflows/a.yml")], &actions).unwrap_err().contains("hardcoded Rust toolchain")
        );
        dir.write(
            ".github/workflows/a.yml",
            "name: A\non: push\njobs:\n  a:\n    runs-on: ubuntu-latest\n    steps:\n      - run: rustup-init --default-toolchain 1.99.1\n",
        );
        assert!(
            check_toolchain_pins(dir.path(), &[String::from(".github/workflows/a.yml")], &actions)
                .unwrap_err()
                .contains("hardcoded `--default-toolchain")
        );
        // HV-654: parameterized `--default-toolchain=$VAR` passes, while `#` inside quotes cannot hide a hardcoded pin.
        dir.write(
            ".github/workflows/a.yml",
            "name: A\non: push\njobs:\n  a:\n    runs-on: ubuntu-latest\n    steps:\n      - run: rustup-init --default-toolchain=\"$TOOLCHAIN\" --default-toolchain=${{ env.TC }}\n",
        );
        assert!(check_toolchain_pins(dir.path(), &[String::from(".github/workflows/a.yml")], &actions).is_ok());
        for bad_line in [
            "echo \"a # b\" && rustup-init --default-toolchain 1.85.0",
            "rustup-init --default-toolchain=\"$TOOLCHAIN\" && rustup-init --default-toolchain=1.85.0",
        ] {
            dir.write(
                ".github/workflows/a.yml",
                &format!("name: A\non: push\njobs:\n  a:\n    runs-on: ubuntu-latest\n    steps:\n      - run: {bad_line}\n"),
            );
            assert!(
                check_toolchain_pins(dir.path(), &[String::from(".github/workflows/a.yml")], &actions)
                    .unwrap_err()
                    .contains("hardcoded `--default-toolchain"),
                "expected hardcoded pin error for `{bad_line}`"
            );
        }

        assert!(report_lint_outcome(false, false, 1, 0).unwrap_err().contains("actionlint"));
        assert!(report_lint_outcome(false, false, 1, 2).unwrap_err().contains("neither `actionlint` nor `shellcheck`"));

        if has_tool("git") {
            let corrupt = TestDir::new("wf-corrupt-git");
            std::fs::create_dir_all(corrupt.join(".git")).unwrap();
            assert!(collect_shell_scripts(corrupt.path()).is_err());
        }
        #[cfg(unix)]
        {
            let s = TestDir::new("wf-symlink");
            s.write("outside.yml", "name: O\non: push\njobs: {}\n");
            std::fs::create_dir_all(s.join(".github/workflows")).unwrap();
            std::os::unix::fs::symlink(s.join("outside.yml"), s.join(".github/workflows/link.yml")).unwrap();
            assert!(collect_workflow_files(s.path()).unwrap_err().contains("symlink"));
            std::fs::create_dir_all(s.join(".github/actions/setup")).unwrap();
            std::os::unix::fs::symlink(s.join("outside.yml"), s.join(".github/actions/setup/action.yml")).unwrap();
            assert!(collect_action_files(s.path()).unwrap_err().contains("symlink"));
        }
    }

    #[test]
    fn cb1373_pr_trigger_scoping_parses_yaml_lists_and_rejects_comment_spoofs() {
        let valid_block_pr = "\
name: Block PR
on:
  pull_request:
    branches:
      - 'main'
    types:
      - ready_for_review
      - reopened
      - opened
      - synchronize
jobs:
  check:
    if: >-
      github.event_name != 'pull_request' ||
      github.event.pull_request.draft == false
    runs-on: ubuntu-latest
    steps:
      - run: echo ok
";
        assert!(check_pr_trigger_scoping_source("block.yml", valid_block_pr).is_ok());

        let comment_spoofed_pr = "\
name: Spoofed
on:
  pull_request:
    # branches: [main]
    # types: [opened, synchronize, reopened, ready_for_review]
    types: [opened]
jobs:
  check:
    # if: github.event.pull_request.draft == false
    runs-on: ubuntu-latest
    steps:
      - run: echo ok
";
        assert!(check_pr_trigger_scoping_source("spoof.yml", comment_spoofed_pr).unwrap_err().contains("branches"));

        let missing_draft_pr = "\
name: NoDraftGuard
on:
  pull_request:
    branches: [main]
    types: [opened, synchronize, reopened, ready_for_review]
jobs:
  check:
    runs-on: ubuntu-latest
    steps:
      - run: echo ok
";
        assert!(check_pr_trigger_scoping_source("nodraft.yml", missing_draft_pr).unwrap_err().contains("draft"));

        let label_opt_in = "\
name: OptIn
on:
  pull_request:
    types: [labeled]
jobs:
  perf:
    if: github.event.label.name == 'perf'
    runs-on: ubuntu-latest
    steps:
      - run: echo ok
";
        assert!(check_pr_trigger_scoping_source("optin.yml", label_opt_in).is_ok());

        let ws = crate::workspace_root().unwrap();
        let ws_workflows = collect_workflow_files(&ws).unwrap();
        assert!(check_pr_trigger_scoping(&ws, &ws_workflows).is_ok());
    }
}
