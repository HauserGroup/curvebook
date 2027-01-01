//! Workspace quality gates, packaging helpers, and architectural checks for CurveBook.
#![forbid(unsafe_code)]
#![doc(test(attr(forbid(unsafe_code))))]
#![deny(clippy::indexing_slicing)]

mod assets;
pub mod brands;
mod bundle;
mod ci;
mod ci_quick;
mod citations;
mod cleanroom;
mod commands;
mod contributors;
mod corpus;
mod coverage;
mod design_tokens;
mod dist_walker;
#[cfg(feature = "docs-site")]
mod docs_site;
mod ico;
mod layers;
mod licenses;
mod msix;
mod pages_site;
mod pending;
mod release_scan;
mod rust_lex;
mod rustc_lock;
pub mod scan_util;
mod schemas;
mod screenshots;
mod secrets;
mod slot_lock;
mod stats;
mod status;
mod telemetry;
pub mod text_decode;
mod version;
mod workflow_security;
mod workflows;
pub mod zip_read;

use std::ffi::{OsStr, OsString};
#[cfg(not(feature = "docs-site"))]
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::Duration;

const HELP: &str = "\
usage: cargo xtask <command> [args...]

commands:
  ci [stage]            run default gates or build/policy/lint/tests/doctests/features/performance
  ci quick [--direct|--transitive] [--base <ref>]
                        policy gates + reverse-dep clippy + direct-crate tests (use --transitive for rdep tests)
  test [args...]        run workspace test suite (uses cargo-nextest when installed, else cargo test)
  layers                verify L0..L7 dependency rules, UI-crate isolation, and source hygiene
  secrets [--history]   scan repo (or git history additions) for API tokens, private keys, and local paths
  pending [--count]     list or count open ROADMAP.md checklist items with R<m>.<n> section IDs
  status                verify STATUS.md and ROADMAP.md tables have unique first-column keys
  licenses [--html [out]] verify deny policy/lockfile sources offline and optionally emit HTML report
  telemetry             verify zero-telemetry policy across crates, Rust sources, and workflows
  workflows             lint GitHub Actions workflows (actionlint) and shell scripts (shellcheck)
  screenshots [--check] generate (or verify) clean-room 1440x900 README workspace PNGs in docs/images/
  assets                verify all non-code assets are attributed in ASSETS.md
  brands                verify user-facing strings and packaging contain no competitor trademarks
  cleanroom             verify no vendor copyright headers or vendor-created fixtures exist
  citations             verify D1 literature citations across math, stats, fit, and transform
  design-tokens [--verbose]
                        verify raw UI colours and sizes in crates/ui-egui/src stay within ratcheted ceilings
  i18n-report           report untranslated locale keys in curvebook-ui-egui
  commands [--check]    regenerate (or verify) docs/commands.md from curvebook-engine
  schemas [--check]     regenerate (or verify) docs/schemas/*.schema.json from curvebook-format
  docs-site [--check] [--output <dir>] [--build-manual [<dir>]] [--manual-dir <dir>] [--release <ver>] [--sitemap]
                        build (or verify) the static GitHub Pages documentation site (requires `--features docs-site`)
  pages-stage [--manual-dir <dir>] (<dir> | --list | --check)
                        copy only the published Pages site files into <dir> (or list / verify them)
  corpus [--fetch]      run offline corpus & NIST StRD suites (optionally fetch corpus/nist-strd)
  coverage [-p <crate>] write a local cargo-llvm-cov lcov + HTML report (diagnostic; no threshold)
  bundle                build release binaries and assemble dist/CurveBook.app
  msix --arch <arch> --package-version <A.B.C.0>  package Windows binaries for Microsoft Store
  release-scan <dir>    unpack release assets and run SHA-256, brand, cleanroom & asset gates
  ico <out> <png...>    pack PNG frames (<=256px) into a Windows .ico container
  version [set <ver>]   print or update [workspace.package] version
  stats [--exact]       print line and test counts across workspace crates
  contributors          refresh contributors/contributors.json from git history and people.toml
";

pub fn run_cli() -> ExitCode {
    if let Some(lock) = std::env::var_os(rustc_lock::LOCK_ENV).filter(|value| !value.is_empty()) {
        let argv: Vec<OsString> = std::env::args_os().skip(1).collect();
        return rustc_lock::wrap(Path::new(&lock), &argv);
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    match dispatch(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("xtask error: {err}");
            ExitCode::FAILURE
        }
    }
}

fn dispatch(args: &[String]) -> Result<(), String> {
    let root = workspace_root()?;
    let Some((cmd, rest)) = args.split_first() else {
        print!("{HELP}");
        return Ok(());
    };
    match cmd.as_str() {
        "-h" | "--help" | "help" => {
            print!("{HELP}");
            Ok(())
        }
        "ci" => ci::run(&root, rest),
        "test" => cmd_test(&root, rest),
        "layers" => run_no_args("layers", rest, || cmd_layers(&root)),
        "secrets" => secrets::run_cli(&root, rest),
        "pending" => pending::run(&root, rest),
        "status" => run_no_args("status", rest, || status::run(&root)),
        "licenses" => licenses::run(&root, rest),
        "telemetry" => telemetry::run(&root, rest),
        "workflows" => workflows::run(&root, rest),
        "screenshots" => screenshots::run(&root, rest),
        "assets" => run_no_args("assets", rest, || assets::run(&root)),
        "brands" => run_no_args("brands", rest, || brands::run(&root)),
        "cleanroom" => run_no_args("cleanroom", rest, || cleanroom::run(&root)),
        "citations" => citations::run(&root, rest),
        "design-tokens" => design_tokens::run(&root, rest),
        "i18n-report" => run_no_args("i18n-report", rest, || cmd_i18n_report(&root)),
        "commands" => commands::run_cli(&root, rest),
        "schemas" => schemas::run_cli(&root, rest),
        "docs-site" => cmd_docs_site(&root, rest),
        "pages-stage" => pages_site::run(&root, rest),
        "corpus" => corpus::run(&root, rest),
        "coverage" => coverage::run(&root, rest),
        "bundle" => run_no_args("bundle", rest, || bundle::run(&root)),
        "msix" => msix::run(&root, rest),
        "release-scan" => release_scan::run(&root, rest),
        "ico" => ico::run(rest),
        "version" => version::run(&root, rest),
        "stats" => match parse_single_flag_with_help(rest, "--exact", "usage: cargo xtask stats [--exact]")? {
            Some(exact) => stats::run(&root, exact),
            None => Ok(()),
        },
        "contributors" => run_no_args("contributors", rest, || contributors::run(&root)),
        other => Err(format!("unknown xtask command `{other}`\n\n{HELP}")),
    }
}

fn run_no_args(cmd: &str, args: &[String], action: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
    match args {
        [] => action(),
        [a] if a == "-h" || a == "--help" => {
            println!("usage: cargo xtask {cmd}");
            Ok(())
        }
        _ => Err(format!("unknown argument(s) `{}`; usage: cargo xtask {cmd}", args.join(" "))),
    }
}

pub(crate) fn parse_single_flag_with_help(args: &[String], flag: &str, usage: &str) -> Result<Option<bool>, String> {
    match args {
        [] => Ok(Some(false)),
        [a] if a == flag => Ok(Some(true)),
        [a] if a == "-h" || a == "--help" => {
            println!("{usage}");
            Ok(None)
        }
        _ => Err(format!("unknown argument(s) `{}`; {usage}", args.join(" "))),
    }
}

#[cfg(feature = "docs-site")]
fn cmd_docs_site(root: &Path, rest: &[String]) -> Result<(), String> {
    docs_site::run_cli(root, rest)
}

#[cfg(not(feature = "docs-site"))]
fn cmd_docs_site(_root: &Path, _rest: &[String]) -> Result<(), String> {
    Err(String::from("`docs-site` requires `--features docs-site` (for example `cargo run -p xtask --features docs-site -- docs-site`)"))
}

pub(crate) fn resolve_target_dir_from_env(root: &Path) -> PathBuf {
    std::env::var_os("CARGO_TARGET_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .map_or_else(|| root.join("target"), |p| if p.is_absolute() { p } else { root.join(p) })
}

fn resolve_prebuilt_example_bin(dir: &Path, example: &str) -> Result<PathBuf, String> {
    if example.is_empty() || example.contains('/') || example.contains('\\') || example.contains("..") || example.contains('\0') {
        return Err(format!("invalid example binary name `{example}`"));
    }
    let bin = dir.join(format!("{example}{}", std::env::consts::EXE_SUFFIX));
    if !bin.is_file() {
        return Err(format!("CURVEBOOK_PREBUILT_EXAMPLES_DIR is set, but prebuilt example binary `{}` was not found", bin.display()));
    }
    Ok(bin)
}

pub(crate) fn run_workspace_example(root: &Path, package: &str, example: &str, args: &[&str]) -> Result<Vec<u8>, String> {
    if let Some(dir) = std::env::var_os("CURVEBOOK_PREBUILT_EXAMPLES_DIR").filter(|v| !v.is_empty()).map(PathBuf::from) {
        let bin = resolve_prebuilt_example_bin(&dir, example)?;
        let bin_str = bin.to_str().ok_or_else(|| format!("non-UTF-8 prebuilt example path {}", bin.display()))?;
        let out = dev_tool_command(bin_str)
            .current_dir(root)
            .args(args.iter().copied())
            .wall_timeout(Duration::from_secs(900))
            .idle_timeout(Duration::from_secs(600))
            .run()
            .map_err(|e| format!("run prebuilt example {}: {e}", bin.display()))?;
        if !out.success {
            return Err(format!(
                "prebuilt example `{}` failed ({:?}):\n{}",
                bin.display(),
                out.status_code,
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
        return Ok(out.stdout);
    }
    let target_dir = resolve_target_dir_from_env(root);
    let target_str = target_dir.to_str().ok_or_else(|| format!("non-UTF-8 target dir {}", target_dir.display()))?;
    let mut cmd_args = vec!["run", "--locked", "-p", package, "--example", example];
    if !args.is_empty() {
        cmd_args.push("--");
        cmd_args.extend_from_slice(args);
    }
    let out = dev_tool_command("cargo")
        .current_dir(root)
        .env("CARGO_TARGET_DIR", target_str)
        .args(cmd_args)
        .wall_timeout(Duration::from_secs(900))
        .idle_timeout(Duration::from_secs(600))
        .run()
        .map_err(|e| format!("cargo run -p {package} --example {example}: {e}"))?;
    if !out.success {
        return Err(format!(
            "`cargo run --locked -p {package} --example {example}` failed ({:?}):\n{}",
            out.status_code,
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(out.stdout)
}

fn is_curvebook_workspace_root(dir: &Path) -> bool {
    if !dir.join("xtask").join("Cargo.toml").is_file() {
        return false;
    }
    std::fs::read_to_string(dir.join("Cargo.toml")).is_ok_and(|s| s.lines().any(|line| line.trim() == "[workspace]"))
}

fn find_workspace_root_from(start: &Path) -> Option<PathBuf> {
    start.ancestors().find(|dir| is_curvebook_workspace_root(dir)).map(Path::to_path_buf)
}

pub(crate) fn workspace_root() -> Result<PathBuf, String> {
    if let Ok(cwd) = std::env::current_dir()
        && let Some(root) = find_workspace_root_from(&cwd)
    {
        return Ok(root);
    }
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| String::from("xtask manifest has no parent workspace directory"))
}

pub(crate) fn repo_files(root: &Path) -> Result<Vec<String>, String> {
    let listed = git_ls_files_nul(root, &["-c", "core.quotePath=false", "ls-files", "-z", "--cached", "--others", "--exclude-standard"])?;
    let deleted: std::collections::HashSet<String> =
        git_ls_files_nul(root, &["-c", "core.quotePath=false", "ls-files", "-z", "--deleted"])?.into_iter().collect();
    let mut files: Vec<String> = listed.into_iter().filter(|p| !deleted.contains(p)).collect();
    files.sort();
    files.dedup();
    for path in &files {
        let full = root.join(path);
        let meta = std::fs::symlink_metadata(&full).map_err(|e| format!("repo file `{path}` is not accessible: {e}"))?;
        if !meta.file_type().is_file() {
            return Err(format!("repo path `{path}` is not a regular file"));
        }
        std::fs::File::open(&full).map_err(|e| format!("repo file `{path}` cannot be opened for reading: {e}"))?;
    }
    Ok(files)
}

fn git_ls_files_nul(root: &Path, args: &[&str]) -> Result<Vec<String>, String> {
    let out = dev_tool_command("git")
        .current_dir(root)
        .args(args.iter().copied())
        .wall_timeout(Duration::from_secs(60))
        .idle_timeout(Duration::from_secs(30))
        .run()
        .map_err(|e| format!("git {}: {e}", args.join(" ")))?;
    if !out.success {
        return Err(format!("git {} failed: {}", args.join(" "), String::from_utf8_lossy(&out.stderr)));
    }
    out.stdout
        .split(|&b| b == 0)
        .filter(|r| !r.is_empty())
        .map(|r| std::str::from_utf8(r).map(str::to_owned).map_err(|e| format!("git ls-files utf-8: {e}")))
        .collect()
}

fn run_cargo_metadata(root: &Path, no_deps: bool) -> Result<serde_json::Value, String> {
    let mut args = vec!["metadata"];
    if root.join("Cargo.lock").is_file() {
        args.push("--locked");
    }
    args.extend(["--format-version", "1"]);
    if no_deps {
        args.push("--no-deps");
    }
    let out = dev_tool_command("cargo")
        .current_dir(root)
        .args(&args)
        .wall_timeout(Duration::from_secs(120))
        .idle_timeout(Duration::from_secs(60))
        .run()
        .map_err(|e| format!("cargo metadata: {e}"))?;
    if !out.success {
        return Err(format!("cargo metadata failed: {}", String::from_utf8_lossy(&out.stderr)));
    }
    serde_json::from_slice(&out.stdout).map_err(|e| format!("cargo metadata json: {e}"))
}

pub(crate) fn cargo_metadata(root: &Path) -> Result<serde_json::Value, String> {
    run_cargo_metadata(root, true)
}
pub(crate) fn cargo_metadata_resolved(root: &Path) -> Result<serde_json::Value, String> {
    run_cargo_metadata(root, false)
}

fn cmd_layers(root: &Path) -> Result<(), String> {
    let graph = layers::from_metadata(&cargo_metadata_resolved(root)?)?;
    let mut violations = layers::check(&graph);
    violations.extend(layers::check_manifest_patches(root));
    let (hygiene, file_sizes) = layers::check_all_hygiene_and_sizes(root);
    if violations.is_empty() && hygiene.is_empty() && file_sizes.is_empty() {
        println!("layers: all {} workspace packages satisfy L0..L7 dependency rules, source hygiene, and file-size caps", graph.len());
        return Ok(());
    }
    let lines: Vec<String> = violations
        .iter()
        .map(ToString::to_string)
        .chain(hygiene.iter().map(ToString::to_string))
        .chain(file_sizes.iter().map(ToString::to_string))
        .collect();
    Err(scan_util::format_error_list("layer/hygiene violation(s)", &lines))
}

fn cmd_test(root: &Path, extra: &[String]) -> Result<(), String> {
    let use_nextest = has_cargo_nextest();
    let mut args: Vec<String> = (if use_nextest { &["nextest", "run"][..] } else { &["test"] })
        .iter()
        .chain(&["--locked", "--workspace", "--all-targets"])
        .map(|&s| s.to_owned())
        .collect();
    args.extend_from_slice(extra);
    run_cargo(root, &args)?;
    if extra.is_empty() {
        run_cargo(root, &ci::docs_site_test_args(use_nextest))?;
    }
    Ok(())
}

#[cfg(feature = "docs-site")]
fn cmd_i18n_report(_root: &Path) -> Result<(), String> {
    let summary = curvebook_ui_egui::i18n::verify_untranslated_report()?;
    println!("{summary}");
    Ok(())
}

#[cfg(not(feature = "docs-site"))]
fn cmd_i18n_report(root: &Path) -> Result<(), String> {
    const TEST_PATH: &str = "i18n::tests::untranslated_report";
    let args = ["test", "--locked", "-p", "curvebook-ui-egui", "--lib", TEST_PATH, "--", "--exact", "--nocapture"];
    println!("+ cargo {}", args.join(" "));
    let out = dev_tool_command("cargo")
        .current_dir(root)
        .args(args)
        .wall_timeout(Duration::from_secs(600))
        .idle_timeout(Duration::from_secs(180))
        .run()
        .map_err(|e| format!("cargo i18n-report: {e}"))?;
    let _ = std::io::stdout().write_all(&out.stdout);
    let _ = std::io::stderr().write_all(&out.stderr);
    if !out.success {
        return Err(format!("cargo i18n-report failed ({:?})", out.status_code));
    }
    verify_exact_single_test_passed(&String::from_utf8_lossy(&out.stdout), TEST_PATH)
}

#[cfg(any(test, not(feature = "docs-site")))]
fn verify_exact_single_test_passed(stdout: &str, test_name: &str) -> Result<(), String> {
    let summary = stdout
        .lines()
        .find_map(|l| l.trim().strip_prefix("test result: ok."))
        .ok_or_else(|| format!("i18n-report: expected `test result: ok.` summary for `{test_name}`"))?;
    let parse_k = |sfx: &str| summary.split(';').find_map(|p| p.trim().strip_suffix(sfx)?.trim().parse::<usize>().ok());
    if (parse_k(" passed"), parse_k(" failed"), parse_k(" ignored")) != (Some(1), Some(0), Some(0)) {
        return Err(format!(
            "i18n-report: expected exact single passing test for `{test_name}` (1 passed; 0 failed; 0 ignored), got `{}`",
            summary.trim()
        ));
    }
    if !stdout.lines().any(|l| l.trim_start().starts_with(&format!("test {test_name} ..."))) {
        return Err(format!("i18n-report: output did not execute `{test_name}`"));
    }
    Ok(())
}

fn cargo_home_bin_dir(cargo_home: Option<&OsStr>, home: Option<&OsStr>, userprofile: Option<&OsStr>) -> Option<PathBuf> {
    if let Some(ch) = cargo_home.filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(ch).join("bin"));
    }
    home.filter(|v| !v.is_empty()).or_else(|| userprofile.filter(|v| !v.is_empty())).map(|h| PathBuf::from(h).join(".cargo").join("bin"))
}

fn append_dir_to_path_if_missing(current_path: Option<&OsStr>, extra_dir: &Path) -> Option<OsString> {
    let mut dirs: Vec<PathBuf> = current_path.map(std::env::split_paths).into_iter().flatten().collect();
    if dirs.iter().any(|dir| dir == extra_dir) {
        return None;
    }
    dirs.push(extra_dir.to_path_buf());
    std::env::join_paths(dirs).ok()
}

fn cargo_path_with_fallback() -> Option<OsString> {
    let (ch, h, up) = (std::env::var_os("CARGO_HOME"), std::env::var_os("HOME"), std::env::var_os("USERPROFILE"));
    let bin_dir = cargo_home_bin_dir(ch.as_deref(), h.as_deref(), up.as_deref())?;
    bin_dir.is_dir().then(|| append_dir_to_path_if_missing(std::env::var_os("PATH").as_deref(), &bin_dir)).flatten()
}

pub(crate) fn cargo_command() -> Command {
    let mut cmd = Command::new("cargo");
    if let Some(path) = cargo_path_with_fallback() {
        cmd.env("PATH", path);
    }
    cmd
}

fn run_cargo_strs(root: &Path, args: &[&str]) -> Result<(), String> {
    run_cargo_strs_with_target_dir(root, args, None)
}

fn run_cargo(root: &Path, args: &[String]) -> Result<(), String> {
    run_cargo_with_target_dir(root, args, None)
}

pub(crate) fn run_cargo_strs_with_target_dir(root: &Path, args: &[&str], target_dir: Option<&Path>) -> Result<(), String> {
    run_cargo_with_target_dir(root, &args.iter().map(|&s| s.to_owned()).collect::<Vec<_>>(), target_dir)
}

pub(crate) fn run_cargo_with_target_dir(root: &Path, args: &[String], target_dir: Option<&Path>) -> Result<(), String> {
    println!("+ cargo {}", args.join(" "));
    let mut cmd = cargo_command();
    cmd.current_dir(root).args(args);
    if let Some(dir) = target_dir {
        cmd.env("CARGO_TARGET_DIR", dir);
    }
    let status = cmd.status().map_err(|e| format!("cargo {}: {e}", args.join(" ")))?;
    if status.success() { Ok(()) } else { Err(format!("`cargo {}` failed with {status}", args.join(" "))) }
}

fn has_cargo_nextest() -> bool {
    cargo_command().args(["nextest", "--version"]).output().is_ok_and(|o| o.status.success())
}

const DEV_TOOL_FORWARD_ENV_KEYS: &str = "PATH PATHEXT CARGO CARGO_HOME CARGO_TARGET_DIR CARGO_NET_OFFLINE RUSTUP_HOME RUSTUP_TOOLCHAIN RUSTC RUSTC_WRAPPER XTASK_RUSTC_LOCK XTASK_RUSTC_INNER_WRAPPER RUSTFMT RUSTFLAGS RUSTDOCFLAGS LLVM_COV LLVM_PROFDATA CC CXX AR SDKROOT DEVELOPER_DIR MACOSX_DEPLOYMENT_TARGET CI GITHUB_ACTIONS HTTPS_PROXY HTTP_PROXY NO_PROXY SSL_CERT_FILE SSL_CERT_DIR";

fn dev_tool_command_with_env(program: &str, lookup: impl Fn(&str) -> Option<String>) -> curvebook_platform::process::ProcessCommand {
    let mut cmd = curvebook_platform::process::ProcessCommand::new(program);
    for key in DEV_TOOL_FORWARD_ENV_KEYS.split_ascii_whitespace() {
        if let Some(val) = lookup(key)
            && !val.is_empty()
        {
            cmd = cmd.env(key, val);
        }
    }
    if program == "cargo"
        && let Some(path) = cargo_path_with_fallback().and_then(|p| p.into_string().ok())
    {
        cmd = cmd.env("PATH", path);
    }
    cmd
}

pub fn dev_tool_command(program: &str) -> curvebook_platform::process::ProcessCommand {
    dev_tool_command_with_env(program, |key| std::env::var(key).ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan_util::test_support::TestDir;

    #[test]
    fn repo_files_handles_non_ascii_deleted_and_unreadable() {
        let dir = TestDir::git_repo("main-non-ascii");
        for rel in ["assets/logó.png", "assets/a\"b.png", "crates/format/tests/fixtures/données.pzfx"] {
            dir.write(rel, "fixture");
        }
        dir.run_git(&["add", "--", "assets", "crates"]);
        dir.write("packaging/linux/résumé.desktop", "[Desktop Entry]\n");
        assert_eq!(
            repo_files(dir.path()).unwrap(),
            vec!["assets/a\"b.png", "assets/logó.png", "crates/format/tests/fixtures/données.pzfx", "packaging/linux/résumé.desktop"]
        );

        let del = TestDir::git_repo("main-deleted");
        del.write("kept.txt", "ok");
        del.write("removed.txt", "gone");
        del.run_git(&["add", "--", "kept.txt", "removed.txt"]);
        del.run_git(&["commit", "-m", "initial"]);
        std::fs::remove_file(del.join("removed.txt")).unwrap();
        assert_eq!(repo_files(del.path()).unwrap(), vec!["kept.txt"]);

        #[cfg(unix)]
        {
            use std::os::unix::fs::{PermissionsExt, symlink};
            let s = TestDir::git_repo("main-symlink");
            symlink("/nonexistent/target", s.join("broken.txt")).unwrap();
            s.run_git(&["add", "--", "broken.txt"]);
            assert!(repo_files(s.path()).is_err());

            let p = TestDir::git_repo("main-unreadable");
            let secret = p.write("unreadable.txt", "data");
            p.run_git(&["add", "--", "unreadable.txt"]);
            std::fs::set_permissions(&secret, std::fs::Permissions::from_mode(0o000)).unwrap();
            let res = repo_files(p.path());
            let _ = std::fs::set_permissions(&secret, std::fs::Permissions::from_mode(0o644));
            assert!(res.is_err());
        }
    }

    #[test]
    fn i18n_report_parse_single_flag_dev_tool_and_cargo_path_fallback() {
        const TEST: &str = "i18n::tests::untranslated_report";
        for ok in [
            "running 1 test\ntest i18n::tests::untranslated_report ... ok\n\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out\n",
            "running 1 test\nreport\ntest i18n::tests::untranslated_report ... ok\n\ntest result: ok. 1 passed; 0 failed; 0 ignored;\n",
        ] {
            assert!(verify_exact_single_test_passed(ok, TEST).is_ok());
        }
        for bad in [
            "test result: ok. 0 passed; 0 failed; 0 ignored;\n",
            "test i18n::tests::untranslated_report ... ok\ntest result: ok. 11 passed; 0 failed; 0 ignored;\n",
            "test i18n::tests::untranslated_report ... ignored\ntest result: ok. 0 passed; 0 failed; 1 ignored;\n",
            "test other::test ... ok\ntest result: ok. 1 passed; 0 failed; 0 ignored;\n",
            "test i18n::tests::untranslated_report ... FAILED\ntest result: FAILED. 0 passed; 1 failed; 0 ignored;\n",
        ] {
            assert!(verify_exact_single_test_passed(bad, TEST).is_err(), "{bad}");
        }
        let out = dev_tool_command("rustfmt").arg("--version").run().expect("rustfmt on host PATH should execute");
        assert!(out.success && String::from_utf8_lossy(&out.stdout).contains("rustfmt"));
        assert_eq!(
            cargo_home_bin_dir(Some(OsStr::new("/custom/cargo")), Some(OsStr::new("/opt/dev")), None),
            Some(PathBuf::from("/custom/cargo/bin"))
        );
        assert_eq!(cargo_home_bin_dir(Some(OsStr::new("")), Some(OsStr::new("/opt/dev")), None), Some(PathBuf::from("/opt/dev/.cargo/bin")));
        assert_eq!(cargo_home_bin_dir(None, None, Some(OsStr::new("D:\\dev"))), Some(PathBuf::from("D:\\dev/.cargo/bin")));
        assert_eq!(cargo_home_bin_dir(None, None, None), None);
        let existing = std::env::join_paths([Path::new("/usr/local/bin"), Path::new("/usr/bin")]).unwrap();
        let updated = append_dir_to_path_if_missing(Some(existing.as_os_str()), Path::new("/opt/dev/.cargo/bin")).unwrap();
        assert_eq!(
            std::env::split_paths(&updated).collect::<Vec<_>>(),
            vec![PathBuf::from("/usr/local/bin"), PathBuf::from("/usr/bin"), PathBuf::from("/opt/dev/.cargo/bin")]
        );
        assert!(append_dir_to_path_if_missing(Some(updated.as_os_str()), Path::new("/opt/dev/.cargo/bin")).is_none());
        assert_eq!(
            (
                parse_single_flag_with_help(&[], "--check", "u"),
                parse_single_flag_with_help(&["--check".into()], "--check", "u"),
                parse_single_flag_with_help(&["--help".into()], "--check", "u"),
            ),
            (Ok(Some(false)), Ok(Some(true)), Ok(None))
        );
        assert!(
            parse_single_flag_with_help(&["--chck".into()], "--check", "u").is_err()
                && parse_single_flag_with_help(&["--check".into(), "--check".into()], "--check", "u").is_err()
        );
        assert!(run_no_args("status", &[], || Ok(())).is_ok());
        assert!(run_no_args("status", &["--help".into()], || Err(String::from("should not run"))).is_ok());
        assert!(run_no_args("status", &["--bogus".into()], || Ok(())).is_err());
        let ex_dir = TestDir::new("prebuilt-examples");
        let bin_name = format!("gen_commands{}", std::env::consts::EXE_SUFFIX);
        let created = ex_dir.write(&bin_name, "bin");
        assert_eq!(super::resolve_prebuilt_example_bin(ex_dir.path(), "gen_commands").unwrap(), created);
        for bad in ["", "../gen_commands", "sub/gen_commands", "gen_schemas"] {
            assert!(super::resolve_prebuilt_example_bin(ex_dir.path(), bad).is_err(), "{bad}");
        }

        // RUSTC_WRAPPER forwarding must also forward XTASK_RUSTC_LOCK and XTASK_RUSTC_INNER_WRAPPER.
        #[cfg(unix)]
        {
            let env_out = dev_tool_command_with_env("sh", |k| match k {
                "PATH" => std::env::var("PATH").ok(),
                "RUSTC_WRAPPER" => Some(String::from("/bin/xtask")),
                "XTASK_RUSTC_LOCK" => Some(String::from("/tmp/cb.lock")),
                "XTASK_RUSTC_INNER_WRAPPER" => Some(String::from("sccache")),
                _ => None,
            })
            .args(["-c", "printf '%s|%s|%s' \"$RUSTC_WRAPPER\" \"$XTASK_RUSTC_LOCK\" \"$XTASK_RUSTC_INNER_WRAPPER\""])
            .run()
            .expect("sh should execute");
            assert!(env_out.success);
            assert_eq!(String::from_utf8_lossy(&env_out.stdout), "/bin/xtask|/tmp/cb.lock|sccache");
        }
    }

    #[test]
    fn workspace_root_resolves_sibling_and_nested_worktrees_from_cwd() {
        let parent = TestDir::new("ws-root-parent");
        parent.write("Cargo.toml", "[workspace]\nmembers = [\"xtask\"]\n");
        parent.write("xtask/Cargo.toml", "[package]\nname = \"xtask\"\n");

        let nested = parent.path().join(".cb-worktrees/wt-b");
        std::fs::create_dir_all(nested.join("xtask")).unwrap();
        std::fs::create_dir_all(nested.join("crates/math")).unwrap();
        std::fs::write(nested.join("Cargo.toml"), "[workspace]\nmembers = [\"xtask\"]\n").unwrap();
        std::fs::write(nested.join("xtask/Cargo.toml"), "[package]\nname = \"xtask\"\n").unwrap();

        let stray = TestDir::new("ws-root-stray");
        stray.write("Cargo.toml", "[package]\nname = \"standalone\"\n");

        assert_eq!(super::find_workspace_root_from(parent.path()), Some(parent.path().to_path_buf()));
        assert_eq!(super::find_workspace_root_from(&nested), Some(nested.clone()));
        assert_eq!(super::find_workspace_root_from(&nested.join("crates/math")), Some(nested));
        assert_eq!(super::find_workspace_root_from(stray.path()), None);
    }
}
