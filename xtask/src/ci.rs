//! The same quality gates, runnable together locally or as independent hosted CI stages.

use std::path::Path;
use std::time::Instant;

#[cfg(feature = "docs-site")]
use crate::docs_site;
use crate::{
    assets, brands, citations, cleanroom, cmd_i18n_report, cmd_layers, cmd_test, cmd_wasm, commands, design_tokens, has_cargo_nextest, licenses,
    pending, run_cargo, run_cargo_strs, schemas, screenshots, secrets, status, telemetry, ui_commands, version, web_fonts, workflows,
};

// Keep genuine benchmark, throughput, and anti-DoS wall-clock suites off the parallel correctness
// runner while letting pure functional GUI/routing/shaping suites (`human_wf_suite`, `r10_ui_shaping`,
// `r10_command_routing`, `r10_29_desktop_import_export`, and non-benchmark `r10_perf_suite` modules)
// execute in parallel in `ci tests` and `ci quick`.
pub(crate) const PERFORMANCE_FILTER: &str = "(binary(*perf*) & not binary(r10_perf_suite) & not binary(desktop_perf_suite)) | binary(r15_2_anova_and_1m_bench) | (binary(desktop_perf_suite) & test(/^r17_3_perf_scenarios::/)) | (binary(r10_perf_suite) & (test(/^grid_perf_s1::spike_s1_/) | test(=r10_phase7_gates::r10_22_b1_cold_startup_under_3s_budget) | test(=r10_phase7_gates::r10_22_b2_mv_categorical_summary_10k_rows_20plus_levels_latency)))";
const HOSTED_STAGES: &[&str] = &["policy", "lint", "tests", "doctests", "features", "performance"];

pub fn run(root: &Path, args: &[String]) -> Result<(), String> {
    match args {
        [] => run_all(root),
        [stage, rest @ ..] if stage == "quick" => crate::ci_quick::run(root, rest),
        [stage] if matches!(stage.as_str(), "build" | "wasm") || HOSTED_STAGES.contains(&stage.as_str()) => run_stage(root, stage),
        _ => Err(format!("usage: cargo xtask ci [quick [--direct|--transitive] [--base <git-ref>]|build|{}|wasm]", HOSTED_STAGES.join("|"))),
    }
}

fn run_all(root: &Path) -> Result<(), String> {
    run_stage(root, "policy")?;
    run_stage(root, "lint")?;
    if has_cargo_nextest() {
        run_stage(root, "tests")?;
        run_stage(root, "performance")?;
    } else {
        // cargo test includes the entire R10 binary; do not execute those tests twice.
        cmd_test(root, &[])?;
    }
    run_stage(root, "doctests")?;
    run_stage(root, "features")?;
    println!("ci: all checks passed");
    Ok(())
}

fn run_stage(root: &Path, stage: &str) -> Result<(), String> {
    let start = Instant::now();
    println!("ci: starting {stage}");
    match stage {
        "build" => build_archive(root)?,
        "policy" => policy(root, true)?,
        "lint" => {
            run_cargo_strs(root, &["clippy", "--locked", "--workspace", "--all-targets", "--", "-D", "warnings"])?;
            run_cargo_strs(root, DOCS_SITE_CLIPPY_ARGS)?;
        }
        "tests" => native_tests(root, false)?,
        "performance" => native_tests(root, true)?,
        "doctests" => {
            run_cargo_strs(root, &["test", "--locked", "--workspace", "--doc"])?;
            rustdoc(root)?;
        }
        "features" => feature_checks(root)?,
        "wasm" => cmd_wasm(root)?,
        _ => return Err(format!("unknown CI stage `{stage}`")),
    }
    println!("ci: {stage} passed in {:.2}s", start.elapsed().as_secs_f64());
    Ok(())
}

/// `RUSTDOCFLAGS` for [`rustdoc`]: every default-on rustdoc lint (broken or private intra-doc
/// links, invalid HTML tags or code-block attributes, bare URLs) fails the build. `missing_docs`
/// is a separate rustc lint and stays off here.
const RUSTDOC_FLAGS: &str = "-D warnings";

/// Build the workspace API docs and fail on any rustdoc warning, so doc links cannot rot silently.
fn rustdoc(root: &Path) -> Result<(), String> {
    let args = ["doc", "--locked", "--workspace", "--no-deps"];
    println!("+ RUSTDOCFLAGS=\"{RUSTDOC_FLAGS}\" cargo {}", args.join(" "));
    let status = std::process::Command::new("cargo")
        .current_dir(root)
        .env("RUSTDOCFLAGS", RUSTDOC_FLAGS)
        .args(args)
        .status()
        .map_err(|e| format!("cargo {}: {e}", args.join(" ")))?;
    if !status.success() {
        return Err(format!("`cargo {}` failed with {status}; fix the rustdoc warnings above", args.join(" ")));
    }
    Ok(())
}

fn require_nextest() -> Result<(), String> {
    if has_cargo_nextest() {
        Ok(())
    } else {
        Err(String::from("this CI stage requires cargo-nextest; install the pinned CI version or use cargo xtask ci for the cargo-test fallback"))
    }
}

fn build_archive(root: &Path) -> Result<(), String> {
    require_nextest()?;
    let args = ["nextest", "archive", "--locked", "--workspace", "--all-targets", "--archive-file", "target/ci-tests.tar.zst"];
    run_cargo_strs(root, &args)?;
    let docs_args = [
        "nextest",
        "archive",
        "--locked",
        "-p",
        "xtask",
        "--features",
        "docs-site",
        "--all-targets",
        "--archive-file",
        "target/ci-xtask-docs-site-tests.tar.zst",
    ];
    run_cargo_strs(root, &docs_args)
}

pub(crate) fn test_args(root: &Path, performance: bool, archive: Option<&str>) -> Vec<String> {
    let mut args = vec!["nextest", "run", "--profile", "ci", "--no-fail-fast"].into_iter().map(String::from).collect::<Vec<_>>();
    if let Some(path) = archive {
        args.extend([String::from("--archive-file"), path.to_owned(), String::from("--workspace-remap"), root.to_string_lossy().into_owned()]);
        // Preserve compile-time CARGO_BIN_EXE_* paths across hosted jobs too.
        args.extend([String::from("--extract-to"), root.to_string_lossy().into_owned(), String::from("--extract-overwrite")]);
    } else {
        args.extend([String::from("--locked"), String::from("--workspace"), String::from("--all-targets")]);
    }
    let filter = if performance { PERFORMANCE_FILTER.to_owned() } else { format!("not ({PERFORMANCE_FILTER})") };
    args.extend([String::from("-E"), filter]);
    if performance {
        args.extend([String::from("--test-threads"), String::from("1")]);
    }
    args
}

pub(crate) const DOCS_SITE_CLIPPY_ARGS: &[&str] =
    &["clippy", "--locked", "-p", "xtask", "--features", "docs-site", "--all-targets", "--", "-D", "warnings"];

// Default-feature `xtask` tests always run immediately before the `--features docs-site` pass in
// `ci tests`, `ci quick`, and `xtask test`. Skip the single `docs-site`-independent `cargo about`
// HTML generation test on the second pass so CI does not run `cargo-about` twice.
const DOCS_SITE_NEXTEST_FILTER: &str = "not test(=audit_p9_sec22::fa_sec22_14_licenses_html_atomic_output_succeeds_offline)";

pub(crate) fn docs_site_test_args(use_nextest: bool) -> Vec<String> {
    docs_site_test_args_for(Path::new("."), use_nextest, None)
}

pub(crate) fn docs_site_test_args_for(root: &Path, use_nextest: bool, archive: Option<&str>) -> Vec<String> {
    if !use_nextest {
        return ["test", "--locked", "-p", "xtask", "--features", "docs-site", "--all-targets"].into_iter().map(String::from).collect();
    }
    let mut args: Vec<String> = ["nextest", "run", "--profile", "ci", "--no-fail-fast"].into_iter().map(String::from).collect();
    if let Some(path) = archive {
        args.extend([String::from("--archive-file"), path.to_owned(), String::from("--workspace-remap"), root.to_string_lossy().into_owned()]);
        args.extend([String::from("--extract-to"), root.to_string_lossy().into_owned(), String::from("--extract-overwrite")]);
    } else {
        args.extend(["--locked", "-p", "xtask", "--features", "docs-site", "--all-targets"].into_iter().map(String::from));
    }
    args.extend([String::from("-E"), String::from(DOCS_SITE_NEXTEST_FILTER)]);
    args
}

fn optional_env_path(key: &str) -> Result<Option<String>, String> {
    match std::env::var(key) {
        Ok(v) if v.is_empty() => Ok(None),
        Ok(v) => Ok(Some(v)),
        Err(std::env::VarError::NotPresent) => Ok(None),
        Err(std::env::VarError::NotUnicode(_)) => Err(format!("{key} must be UTF-8")),
    }
}

fn native_tests(root: &Path, performance: bool) -> Result<(), String> {
    require_nextest()?;
    let archive = optional_env_path("CURVEBOOK_CI_TEST_ARCHIVE")?;
    run_cargo(root, &test_args(root, performance, archive.as_deref()))?;
    if !performance {
        let docs_site_archive = optional_env_path("CURVEBOOK_CI_DOCS_SITE_TEST_ARCHIVE")?;
        run_cargo(root, &docs_site_test_args_for(root, true, docs_site_archive.as_deref()))?;
    }
    Ok(())
}

const FEATURE_CHECK_COMMANDS: &[&[&str]] = &[
    &["test", "--locked", "-p", "curvebook-text", "--no-default-features"],
    // Verify every curvebook-ui-egui target (lib, bins, integration tests) compiles without
    // `bundled-fonts`, then run the unit tests and dedicated `install_fonts` integration test
    // rather than repeating all 90+ GUI workflow and serial performance binaries.
    // Run with `--test-threads=1` so the `r1_s11_08` backgrounded `sh` pasteboard drain test gets
    // the same isolation that `.config/nextest.toml` grants it in the `tests` stage.
    &["check", "--locked", "-p", "curvebook-ui-egui", "--no-default-features", "--all-targets"],
    &["test", "--locked", "-p", "curvebook-ui-egui", "--no-default-features", "--lib", "--test", "install_fonts", "--", "--test-threads=1"],
    &["test", "--locked", "-p", "curvebook-ui-egui", "--no-default-features", "--doc"],
    &["check", "--locked", "-p", "curvebook-mcp", "--no-default-features"],
];

fn feature_checks(root: &Path) -> Result<(), String> {
    for args in FEATURE_CHECK_COMMANDS {
        run_cargo_strs(root, args)?;
    }
    Ok(())
}

/// Every policy gate. `include_i18n` runs the untranslated-locale report, which compiles the
/// `curvebook-ui-egui` test library; `cargo xtask ci quick` skips it unless that crate is
/// directly modified or a workspace-wide build input changed.
pub(crate) fn policy(root: &Path, include_i18n: bool) -> Result<(), String> {
    run_cargo_strs(root, &["fmt", "--all", "--", "--check"])?;
    assets::run(root)?;
    brands::run(root)?;
    cleanroom::run(root)?;
    design_tokens::run(root, &[])?;
    if include_i18n {
        cmd_i18n_report(root)?;
    }
    ui_commands::run(root, true)?;
    commands::run(root, true)?;
    schemas::run(root, true)?;
    #[cfg(feature = "docs-site")]
    {
        docs_site::run_check(root)?;
    }
    #[cfg(not(feature = "docs-site"))]
    {
        if workflows::is_ci_env() {
            return Err(String::from("ci policy: `docs-site` feature is disabled while CI=true; cannot skip `docs-site --check`"));
        }
        println!("ci policy: skipping `docs-site --check` (`docs-site` feature disabled)");
    }
    cmd_layers(root)?;
    secrets::run(root)?;
    licenses::run(root, &[])?;
    telemetry::run(root, &[])?;
    workflows::run(root, &[])?;
    screenshots::run(root, &[String::from("--check")])?;
    // Formerly reached through `r10-gate` inside the monolithic `cmd_ci`; the R10 test
    // binaries themselves now run in the serial `performance` stage.
    web_fonts::check_web_bundle_readiness(root)?;
    citations::run(root, &[])?;
    version::check_citation_cff(root)?;
    pending::run_count(root)?;
    status::run(root)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{FEATURE_CHECK_COMMANDS, HOSTED_STAGES, PERFORMANCE_FILTER, run, test_args};

    #[test]
    fn archived_tests_do_not_rebuild_or_override_the_archived_feature_selection() {
        let args = test_args(Path::new("."), false, Some("tests.tar.zst"));
        assert!(args.windows(2).any(|pair| pair == ["--archive-file", "tests.tar.zst"]));
        assert!(!args.iter().any(|arg| ["--workspace", "--all-targets", "--locked"].contains(&arg.as_str())));
    }

    #[test]
    fn test_stages_use_complementary_filters_and_only_budget_tests_are_serial() {
        let regular = test_args(Path::new("."), false, None);
        let performance = test_args(Path::new("."), true, None);
        assert!(regular.windows(2).any(|pair| pair == ["-E", &format!("not ({PERFORMANCE_FILTER})")]));
        assert!(performance.windows(2).any(|pair| pair == ["-E", PERFORMANCE_FILTER]));
        assert!(!regular.iter().any(|arg| arg == "--test-threads"));
        assert!(performance.windows(2).any(|pair| pair == ["--test-threads", "1"]));
    }

    #[test]
    fn performance_filter_serializes_benchmarks_without_sweeping_functional_gui_suites() {
        for needle in [
            "binary(*perf*)",
            "binary(r15_2_anova_and_1m_bench)",
            "test(/^r17_3_perf_scenarios::/)",
            "test(/^grid_perf_s1::spike_s1_/)",
            "r10_22_b1_cold_startup_under_3s_budget",
            "r10_22_b2_mv_categorical_summary_10k_rows_20plus_levels_latency",
        ] {
            assert!(PERFORMANCE_FILTER.contains(needle), "PERFORMANCE_FILTER must select {needle}");
        }
        assert!(!PERFORMANCE_FILTER.contains("binary(human_wf_*)"), "functional human_wf_suite belongs in parallel `ci tests`");
        assert!(!PERFORMANCE_FILTER.contains("binary(r10_*)"), "functional r10 suites belong in parallel `ci tests`");
    }

    #[test]
    fn workflow_runs_every_hosted_stage_and_keeps_wasm_manual() {
        let workflow = include_str!("../../.github/workflows/ci.yml");
        let setup = include_str!("../../.github/actions/ci-setup/action.yml");
        let expected = format!("stage: [{}]", HOSTED_STAGES.join(", "));
        assert!(workflow.contains(&expected), "hosted CI must include every hosted quality stage");
        assert!(!HOSTED_STAGES.contains(&"wasm"));
        assert!(!workflow.contains("./packaging/web/package.sh"));
        assert!(!setup.contains("wasm32-unknown-unknown"));
        assert!(run(Path::new("."), &[String::from("nonexistent")]).is_err());
    }

    #[test]
    fn feature_checks_compile_all_ui_targets_and_run_only_targeted_no_font_tests() {
        assert_eq!(
            FEATURE_CHECK_COMMANDS,
            &[
                &["test", "--locked", "-p", "curvebook-text", "--no-default-features"][..],
                &["check", "--locked", "-p", "curvebook-ui-egui", "--no-default-features", "--all-targets"][..],
                &[
                    "test",
                    "--locked",
                    "-p",
                    "curvebook-ui-egui",
                    "--no-default-features",
                    "--lib",
                    "--test",
                    "install_fonts",
                    "--",
                    "--test-threads=1"
                ][..],
                &["test", "--locked", "-p", "curvebook-ui-egui", "--no-default-features", "--doc"][..],
                &["check", "--locked", "-p", "curvebook-mcp", "--no-default-features"][..],
            ]
        );
    }

    #[test]
    fn aud_12_04_docs_site_clippy_and_test_commands_enable_docs_site_feature() {
        assert!(super::DOCS_SITE_CLIPPY_ARGS.windows(2).any(|w| w == ["--features", "docs-site"]));
        assert!(super::DOCS_SITE_CLIPPY_ARGS.contains(&"--all-targets"));
        for use_nextest in [true, false] {
            let args = super::docs_site_test_args(use_nextest);
            assert!(args.windows(2).any(|w| w == ["-p", "xtask"]));
            assert!(args.windows(2).any(|w| w == ["--features", "docs-site"]));
            assert!(args.contains(&String::from("--all-targets")));
            assert!(args.contains(&String::from("--locked")));
        }
        let archived = super::docs_site_test_args_for(Path::new("."), true, Some("target/ci-xtask-docs-site-tests.tar.zst"));
        assert!(archived.windows(2).any(|w| w == ["--archive-file", "target/ci-xtask-docs-site-tests.tar.zst"]));
        assert!(archived.windows(2).any(|w| w == ["-E", super::DOCS_SITE_NEXTEST_FILTER]));
        assert!(!archived.iter().any(|arg| ["--locked", "--features", "--all-targets"].contains(&arg.as_str())));
    }
}
