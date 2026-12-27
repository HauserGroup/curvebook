//! The same quality gates, runnable together locally or as independent hosted CI stages.

use std::path::Path;
use std::time::Instant;

#[cfg(feature = "docs-site")]
use crate::docs_site;
use crate::{
    assets, brands, citations, cleanroom, cmd_i18n_report, cmd_layers, cmd_test, commands, design_tokens, has_cargo_nextest, licenses, pending,
    run_cargo, run_cargo_strs, schemas, screenshots, secrets, status, telemetry, ui_commands, version, workflows,
};

// Keep genuine benchmark, throughput, and anti-DoS wall-clock suites off the parallel correctness
// runner while letting pure functional GUI/routing/shaping suites (`human_wf_suite`, `r10_ui_shaping`,
// `desktop_suite`, and non-benchmark `r10_perf_suite` modules) execute in parallel in `ci tests` and `ci quick`.
pub(crate) const PERFORMANCE_FILTER: &str = "(binary(*perf*) & not binary(r10_perf_suite)) | binary(anova_and_1m_perf) | (binary(r10_perf_suite) & (test(/^grid_perf_s1::spike_s1_/) | test(=perf_gates::r10_22_b1_cold_startup_under_3s_budget) | test(=perf_gates::r10_22_b2_mv_categorical_summary_10k_rows_20plus_levels_latency)))";
const HOSTED_STAGES: &[&str] = &["policy", "lint", "tests", "doctests", "features", "performance"];

pub fn run(root: &Path, args: &[String]) -> Result<(), String> {
    match args {
        [] => run_all(root),
        [stage, rest @ ..] if stage == "quick" => crate::ci_quick::run(root, rest),
        [stage] if stage == "build" || HOSTED_STAGES.contains(&stage.as_str()) => run_stage(root, stage),
        _ => Err(format!("usage: cargo xtask ci [quick [--direct|--transitive] [--base <git-ref>]|build|{}]", HOSTED_STAGES.join("|"))),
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
        _ => return Err(format!("unknown CI stage `{stage}`")),
    }
    println!("ci: {stage} passed in {:.2}s", start.elapsed().as_secs_f64());
    Ok(())
}

/// `RUSTDOCFLAGS` for [`rustdoc`]: every default-on rustdoc lint (broken or private intra-doc
/// links, invalid HTML tags or code-block attributes, bare URLs) fails the build. `missing_docs`
/// is a separate rustc lint and stays off here.
const RUSTDOC_FLAGS: &str = "-D warnings";

fn merge_rustdocflags(existing: Option<&str>) -> String {
    match existing.map(str::trim).filter(|s| !s.is_empty()) {
        Some(prev) => format!("{prev} {RUSTDOC_FLAGS}"),
        None => String::from(RUSTDOC_FLAGS),
    }
}

/// Build the workspace API docs and fail on any rustdoc warning, so doc links cannot rot silently.
fn rustdoc(root: &Path) -> Result<(), String> {
    let args = ["doc", "--locked", "--workspace", "--no-deps"];
    let flags = merge_rustdocflags(std::env::var("RUSTDOCFLAGS").ok().as_deref());
    println!("+ RUSTDOCFLAGS=\"{flags}\" cargo {}", args.join(" "));
    let status = crate::cargo_command()
        .current_dir(root)
        .env("RUSTDOCFLAGS", &flags)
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
    test_args_with_partition(root, performance, archive, None)
}

pub(crate) fn test_args_with_partition(root: &Path, performance: bool, archive: Option<&str>, partition: Option<&str>) -> Vec<String> {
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
    } else if let Some(part) = partition {
        args.extend([String::from("--partition"), part.to_owned()]);
    }
    args
}

pub(crate) fn validate_test_partition(spec: &str) -> Result<usize, String> {
    let Some((kind, frac)) = spec.split_once(':') else {
        return Err(format!("invalid CURVEBOOK_CI_TEST_PARTITION `{spec}`: expected `hash:<i>/<n>` or `count:<i>/<n>`"));
    };
    if !matches!(kind, "hash" | "count") {
        return Err(format!("invalid CURVEBOOK_CI_TEST_PARTITION `{spec}`: partition kind must be `hash` or `count`"));
    }
    let Some((idx_raw, total_raw)) = frac.split_once('/') else {
        return Err(format!("invalid CURVEBOOK_CI_TEST_PARTITION `{spec}`: expected `<i>/<n>`"));
    };
    let idx: usize = idx_raw.parse().map_err(|_| format!("invalid CURVEBOOK_CI_TEST_PARTITION `{spec}`: bad shard index `{idx_raw}`"))?;
    let total: usize = total_raw.parse().map_err(|_| format!("invalid CURVEBOOK_CI_TEST_PARTITION `{spec}`: bad shard total `{total_raw}`"))?;
    if idx == 0 || total == 0 || idx > total {
        return Err(format!("invalid CURVEBOOK_CI_TEST_PARTITION `{spec}`: shard index {idx} must be in 1..={total}"));
    }
    Ok(idx)
}

pub(crate) fn partition_runs_docs_site(partition: Option<&str>) -> Result<bool, String> {
    match partition {
        None => Ok(true),
        Some(spec) => Ok(validate_test_partition(spec)? == 1),
    }
}

pub(crate) const DOCS_SITE_CLIPPY_ARGS: &[&str] =
    &["clippy", "--locked", "-p", "xtask", "--features", "docs-site", "--all-targets", "--", "-D", "warnings"];

// Default-feature `xtask` tests always run immediately before the `--features docs-site` pass in
// `ci tests`, `ci quick`, and `xtask test`. Skip the single `docs-site`-independent `cargo about`
// HTML generation test on the second pass so CI does not run `cargo-about` twice.
const DOCS_SITE_NEXTEST_FILTER: &str = "not test(=policy_and_security::fa_sec22_14_licenses_html_atomic_output_succeeds_offline)";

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
    let partition = if performance { None } else { optional_env_path("CURVEBOOK_CI_TEST_PARTITION")? };
    let skip_docs_site = std::env::var("CURVEBOOK_CI_SKIP_DOCS_SITE_TESTS").as_deref() == Ok("1");
    let run_docs_site = !performance && !skip_docs_site && partition_runs_docs_site(partition.as_deref())?;
    run_cargo(root, &test_args_with_partition(root, performance, archive.as_deref(), partition.as_deref()))?;
    if run_docs_site {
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
        assert_eq!(super::merge_rustdocflags(None), "-D warnings");
        assert_eq!(super::merge_rustdocflags(Some("   ")), "-D warnings");
        assert_eq!(super::merge_rustdocflags(Some("--cfg docsrs")), "--cfg docsrs -D warnings");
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
            "binary(anova_and_1m_perf)",
            "test(/^grid_perf_s1::spike_s1_/)",
            "r10_22_b1_cold_startup_under_3s_budget",
            "r10_22_b2_mv_categorical_summary_10k_rows_20plus_levels_latency",
        ] {
            assert!(PERFORMANCE_FILTER.contains(needle), "PERFORMANCE_FILTER must select {needle}");
        }
        assert!(!PERFORMANCE_FILTER.contains("not binary(desktop_perf_suite)"), "desktop_perf_suite now holds only perf_scenarios");
        assert!(!PERFORMANCE_FILTER.contains("binary(human_wf_*)"), "functional human_wf_suite belongs in parallel `ci tests`");
        assert!(!PERFORMANCE_FILTER.contains("binary(r10_*)"), "functional r10 suites belong in parallel `ci tests`");
    }

    #[test]
    fn test_partition_flags_and_docs_site_gating() {
        let sharded = super::test_args_with_partition(Path::new("."), false, Some("target/ci-tests.tar.zst"), Some("hash:2/4"));
        assert!(sharded.windows(2).any(|pair| pair == ["--partition", "hash:2/4"]));
        let perf = super::test_args_with_partition(Path::new("."), true, Some("target/ci-tests.tar.zst"), Some("hash:2/4"));
        assert!(!perf.iter().any(|arg| arg == "--partition"), "serial performance stage must not partition");
        assert!(super::partition_runs_docs_site(None).unwrap());
        assert!(super::partition_runs_docs_site(Some("hash:1/4")).unwrap());
        assert!(!super::partition_runs_docs_site(Some("hash:2/4")).unwrap());
        assert!(super::partition_runs_docs_site(Some("count:1/3")).unwrap());
        assert!(!super::partition_runs_docs_site(Some("count:3/3")).unwrap());
        for bad in ["hash:0/4", "hash:5/4", "bad:1/4", "hash:1", "hash:a/4"] {
            assert!(super::partition_runs_docs_site(Some(bad)).is_err(), "expected `{bad}` to be rejected");
        }
    }

    #[test]
    fn workflow_runs_every_hosted_stage() {
        let workflow = include_str!("../../.github/workflows/ci.yml");
        let setup = include_str!("../../.github/actions/ci-setup/action.yml");
        assert!(workflow.contains("stage: [lint, policy]"), "hosted CI must run independent quality stages (lint and policy) in parallel with build");
        assert!(
            workflow.contains("  features:\n") && workflow.contains("\"$RUNNER_TEMP/curvebook-ci\" ci features"),
            "hosted CI must run the `features` stage on main/dispatch"
        );
        assert!(
            workflow.contains("CARGO_PROFILE_TEST_DEBUG: '0'") && workflow.contains("CARGO_PROFILE_TEST_STRIP: symbols"),
            "hosted CI `build` job must strip debug info from test binaries"
        );
        assert!(
            workflow.contains("cargo test --locked --workspace --doc")
                && workflow.contains("cargo doc --locked --workspace --no-deps")
                && workflow.contains("RUSTDOCFLAGS: '-D warnings'"),
            "hosted CI `build` job must run workspace doctests and rustdoc checks on the warm target directory"
        );
        for stage in ["tests", "performance"] {
            assert!(workflow.contains(&format!("- stage: {stage}")), "hosted CI build-dependent `checks` matrix must include `- stage: {stage}`");
        }
        for shard in 1..=4 {
            assert!(
                workflow.contains(&format!("partition: count:{shard}/4")),
                "hosted CI `tests` matrix must include contiguous shard `count:{shard}/4`"
            );
        }
        assert!(workflow.contains("CURVEBOOK_CI_TEST_PARTITION:"), "hosted CI must forward matrix.partition via env");
        for stage in HOSTED_STAGES {
            if *stage == "doctests" || *stage == "features" {
                continue;
            }
            assert!(
                workflow.contains(&format!("[{stage},"))
                    || workflow.contains(&format!(", {stage},"))
                    || workflow.contains(&format!(", {stage}]"))
                    || workflow.contains(&format!("- stage: {stage}")),
                "hosted CI missing stage `{stage}`"
            );
        }
        assert!(!HOSTED_STAGES.contains(&"wasm"));
        assert!(!workflow.contains("./packaging/web/package.sh"));
        assert!(!setup.contains("wasm32-unknown-unknown"));
        assert!(run(Path::new("."), &[String::from("wasm")]).is_err());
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

    #[test]
    fn ci_filters_and_cache_config_match_real_tests_and_gates() {
        let root = crate::workspace_root().expect("workspace root");
        let nextest_cfg = std::fs::read_to_string(root.join(".config/nextest.toml")).expect("read .config/nextest.toml");
        let ci_yml = include_str!("../../.github/workflows/ci.yml");
        let release_yml = include_str!("../../.github/workflows/release.yml");
        let setup_yml = include_str!("../../.github/actions/ci-setup/action.yml");

        let mut rust_sources = Vec::new();
        crate::scan_util::walk_rel_files(
            &root,
            &root.join("crates"),
            &|p| p.file_name().is_some_and(|n| n == "target"),
            &|p| p.extension().and_then(|e| e.to_str()) == Some("rs"),
            &mut rust_sources,
        )
        .expect("walk crates sources");
        let combined_crates: String =
            rust_sources.iter().map(|rel| std::fs::read_to_string(root.join(rel)).expect("read crate source")).collect::<Vec<_>>().join("\n");

        for fn_name in [
            "s07_05_doc_constructors_and_create_data_reject_oversized_cell_products_without_oom",
            "fa_sec11_03_extract_result_tab_enforces_max_project_cells",
            "fa_sec12_02_project_cell_budget_enforced_across_import_replace_and_generators",
            "g12_undo_cell_budget_evicts_oldest_and_keeps_oversized_newest",
            "fa_sec02_04_project_and_image_asset_deserialize_enforce_budgets",
            "issue_80_project_at_import_limit_saves_and_reopens_and_over_limit_refused_up_front",
            "multi_entry_cumulative_project_cell_budget_enforcement",
            "r1_s11_08_write_os_pasteboard_with_does_not_wait_on_backgrounded_child_stdio",
        ] {
            assert!(nextest_cfg.contains(fn_name), ".config/nextest.toml must serialize `{fn_name}`");
            assert!(combined_crates.contains(&format!("{fn_name}(")), "serialized test `{fn_name}` missing in crates/");
        }
        assert!(!nextest_cfg.contains("audit_p5_sec"), ".config/nextest.toml contains stale audit_p5_sec module path");
        assert!(!nextest_cfg.contains("audit_sec02"), ".config/nextest.toml contains stale audit_sec02 module path");

        assert_release_perf_and_trigger_hygiene(&root, &nextest_cfg, ci_yml, release_yml);

        assert!(setup_yml.contains("shared-key:"), "ci-setup must set shared-key on Swatinem/rust-cache");
        assert!(
            setup_yml.contains("9f12ed4c49936e09b48bf862b595cde2fe64fcbd9d74dfacac6131ca824c8d5f"),
            "ci-setup must pin cargo-deny 0.20.2 SHA-256"
        );
        assert!(
            setup_yml.contains("3ad1e94ea1e63d69d1961f4fb15ccbbe9575d906111f96d2cb4dce6df48f71b4"),
            "ci-setup must pin cargo-about 0.9.3 SHA-256"
        );
        assert!(ci_yml.contains("features:") && ci_yml.contains("FEATURES_RESULT"), "ci.yml must wire features into gate");
        assert!(
            ci_yml.contains("checks-independent:") && ci_yml.contains("CHECKS_INDEPENDENT_RESULT"),
            "ci.yml must wire checks-independent into gate"
        );
        assert!(ci_yml.contains("GITHUB_STEP_SUMMARY"), "ci.yml must emit GitHub step summaries");

        let renders_yml = include_str!("../../.github/workflows/renders.yml");
        let pages_yml = include_str!("../../.github/workflows/pages.yml");
        assert!(renders_yml.contains("shared-key:"), "renders.yml must set shared-key on Swatinem/rust-cache");
        assert!(pages_yml.contains("pages-release-manual-"), "pages.yml must cache immutable release manual snapshots");
    }

    fn assert_release_perf_and_trigger_hygiene(root: &Path, nextest_cfg: &str, ci_yml: &str, release_yml: &str) {
        let perf_gates_src = std::fs::read_to_string(root.join("crates/ui-egui/tests/r10_perf_suite/perf_gates.rs")).expect("read perf_gates.rs");
        let release_perf_yml = include_str!("../../.github/workflows/release-perf.yml");
        let run_release_perf_action = include_str!("../../.github/actions/run-release-perf/action.yml");
        let release_perf_profile =
            nextest_cfg.split("[profile.release-perf]").nth(1).expect("[profile.release-perf] section in .config/nextest.toml");
        for (wf_name, wf_src) in [("ci.yml", ci_yml), ("release-perf.yml", release_perf_yml), ("release.yml", release_yml)] {
            assert!(!wf_src.contains("r10_phase7_gates"), "{wf_name} contains stale r10_phase7_gates filter");
            assert!(!wf_src.contains("r10_22_b2_and_r10_1"), "{wf_name} contains retired r10_22_b2_and_r10_1 filter");
        }
        for (wf_name, wf_src) in [("release-perf.yml", release_perf_yml), ("release.yml", release_yml)] {
            assert!(
                wf_src.contains("uses: ./.github/actions/run-release-perf"),
                "{wf_name} must delegate release performance gates to `./.github/actions/run-release-perf`"
            );
        }
        assert!(run_release_perf_action.contains("--profile release-perf"), "run-release-perf action must run nextest with `--profile release-perf`");
        assert!(
            release_perf_profile.contains("perf_gates::r10_22_b1_cold_startup_under_3s_budget"),
            ".config/nextest.toml [profile.release-perf] must run `perf_gates::r10_22_b1_cold_startup_under_3s_budget`"
        );
        assert!(
            perf_gates_src.contains("fn r10_22_b1_cold_startup_under_3s_budget"),
            "perf_gates.rs missing `fn r10_22_b1_cold_startup_under_3s_budget`"
        );

        // CB-201: Every #[test] in perf_gates.rs that enforces a release-only timing budget
        // (`if !cfg!(debug_assertions)`) must be selected by [profile.release-perf] in .config/nextest.toml.
        let mut release_only_perf_tests = Vec::new();
        let lines: Vec<&str> = perf_gates_src.lines().collect();
        let mut idx = 0;
        while idx < lines.len() {
            if lines[idx].trim() == "#[test]" {
                let mut fn_line = idx + 1;
                while fn_line < lines.len() && !lines[fn_line].trim_start().starts_with("fn ") {
                    fn_line += 1;
                }
                if fn_line < lines.len() {
                    let fn_name = lines[fn_line].trim_start().trim_start_matches("fn ").split('(').next().unwrap_or("").trim();
                    let mut end = fn_line + 1;
                    while end < lines.len() && lines[end].trim() != "#[test]" {
                        end += 1;
                    }
                    let body = lines[fn_line..end].join("\n");
                    if body.contains("!cfg!(debug_assertions)") {
                        release_only_perf_tests.push(fn_name.to_owned());
                    }
                    idx = end;
                    continue;
                }
            }
            idx += 1;
        }
        assert!(
            release_only_perf_tests.iter().any(|n| n == "r10_22_b2_mv_categorical_summary_10k_rows_20plus_levels_latency"),
            "expected r10_22_b2_mv_categorical_summary_10k_rows_20plus_levels_latency in release-only perf gates"
        );
        for fn_name in &release_only_perf_tests {
            let selector = format!("perf_gates::{fn_name}");
            assert!(
                release_perf_profile.contains(&selector),
                ".config/nextest.toml [profile.release-perf] must select release-only timing gate `{selector}`"
            );
        }
        // CB-1984: Every other suite with release-only timing budgets (`desktop_perf_suite`, `stats_perf`,
        // `anova_and_1m_perf::r15_2_egui_1m_column_ci_smoke`) must also be selected in both `.config/nextest.toml`
        // and `.github/actions/run-release-perf/action.yml`.
        for (filter_tok, action_tok) in [
            ("binary(=desktop_perf_suite)", "-p curvebook --test desktop_perf_suite"),
            ("binary(=stats_perf)", "-p curvebook-stats --test stats_perf"),
            ("binary(=anova_and_1m_perf) & test(=r15_2_egui_1m_column_ci_smoke)", "--test anova_and_1m_perf"),
        ] {
            assert!(release_perf_profile.contains(filter_tok), ".config/nextest.toml [profile.release-perf] missing `{filter_tok}`");
            assert!(run_release_perf_action.contains(action_tok), ".github/actions/run-release-perf/action.yml missing `{action_tok}`");
        }
        assert!(
            release_perf_yml.contains("types: [labeled]") && release_perf_yml.contains("github.event.label.name == 'perf'"),
            "release-perf.yml must trigger release-performance gates when the `perf` label is added"
        );
        assert!(ci_yml.contains("install-linker: 'false'"), "ci.yml archive-consuming `checks` jobs must disable clang/lld installation");
    }

    #[test]
    fn pages_and_search_deploy_paths_stay_in_parity() {
        let pages_yml = include_str!("../../.github/workflows/pages.yml");
        let search_deploy_yml = include_str!("../../.github/workflows/search-deploy.yml");

        // Verify Pages push.paths and search-deploy touches_pages stay in 1:1 parity.
        let mut pages_paths = Vec::new();
        let mut in_paths = false;
        for line in pages_yml.lines() {
            if line.trim() == "paths:" {
                in_paths = true;
                continue;
            }
            if in_paths {
                let trimmed = line.trim();
                if let Some(rest) = trimmed.strip_prefix("- \"")
                    && let Some(val) = rest.strip_suffix('"')
                {
                    pages_paths.push(val);
                } else if !trimmed.is_empty() && !trimmed.starts_with('#') {
                    break;
                }
            }
        }
        assert!(!pages_paths.is_empty(), "pages.yml push.paths must not be empty");

        let extract_py_strings = |src: &str, name: &str| -> std::collections::BTreeSet<String> {
            let mut out = std::collections::BTreeSet::new();
            let mut active = false;
            for line in src.lines() {
                let t = line.trim();
                if t.starts_with(&format!("{name} =")) {
                    active = true;
                    if t.ends_with(')') || t.ends_with('}') {
                        for part in t.split('"').skip(1).step_by(2) {
                            out.insert(part.to_owned());
                        }
                        break;
                    }
                    continue;
                }
                if active {
                    if t == ")" || t == "}" {
                        break;
                    }
                    for part in t.split('"').skip(1).step_by(2) {
                        out.insert(part.to_owned());
                    }
                }
            }
            out
        };

        let mut expected_docs_excl_exact = std::collections::BTreeSet::new();
        let mut expected_docs_excl_prefixes = std::collections::BTreeSet::new();
        let mut expected_prefixes = std::collections::BTreeSet::new();
        let mut expected_exact = std::collections::BTreeSet::new();
        for p in pages_paths {
            if p == "docs/**" {
                continue;
            }
            if let Some(neg) = p.strip_prefix('!') {
                if let Some(prefix) = neg.strip_suffix("**").or_else(|| neg.strip_suffix("*.md")) {
                    expected_docs_excl_prefixes.insert(prefix.to_owned());
                } else {
                    expected_docs_excl_exact.insert(neg.to_owned());
                }
            } else if let Some(prefix) = p.strip_suffix("**") {
                expected_prefixes.insert(prefix.to_owned());
            } else {
                expected_exact.insert(p.to_owned());
            }
        }

        for (name, expected) in [
            ("DOCS_EXCLUDED_EXACT", expected_docs_excl_exact),
            ("DOCS_EXCLUDED_PREFIXES", expected_docs_excl_prefixes),
            ("PAGES_PREFIXES", expected_prefixes),
            ("PAGES_EXACT", expected_exact),
        ] {
            assert_eq!(extract_py_strings(search_deploy_yml, name), expected, "search-deploy.yml {name} drifted from pages.yml");
        }
    }

    #[cfg(unix)]
    #[test]
    fn clean_worktrees_script_respects_registered_worktrees_and_idle_targets() {
        use std::process::{Command, Stdio};

        let root = crate::workspace_root().expect("workspace root");
        let script = root.join("scripts/clean-worktrees.sh");
        let base = crate::scan_util::test_support::TestDir::new("clean-wt-test");
        let repo = base.join("repo");
        std::fs::create_dir_all(&repo).expect("create repo dir");
        let git = |cwd: &Path, args: &[&str]| {
            let out = Command::new("git")
                .current_dir(cwd)
                .env("GIT_AUTHOR_NAME", "Test")
                .env("GIT_AUTHOR_EMAIL", "test@example.com")
                .env("GIT_COMMITTER_NAME", "Test")
                .env("GIT_COMMITTER_EMAIL", "test@example.com")
                .args(args)
                .output()
                .expect("run git");
            assert!(out.status.success(), "git {args:?} failed: {}", String::from_utf8_lossy(&out.stderr));
        };

        git(&repo, &["init", "-b", "main"]);
        std::fs::write(repo.join("README.md"), "init\n").expect("write README");
        std::fs::write(repo.join(".gitignore"), "target/\n").expect("write .gitignore");
        git(&repo, &["add", "README.md", ".gitignore"]);
        git(&repo, &["commit", "-m", "init"]);

        let wt_root = repo.join(".cb-worktrees");
        std::fs::create_dir_all(&wt_root).expect("create .cb-worktrees");

        // 1. Plain scratch folder (not a registered worktree) with a target dir.
        let scratch = wt_root.join("scratch-folder");
        std::fs::create_dir_all(scratch.join("target")).expect("create scratch target");
        std::fs::write(scratch.join("target/artifact"), "keep").expect("write scratch artifact");

        // 2-5. Registered worktrees (dirty-merged, clean-unmerged, clean-merged-busy, clean-merged-idle).
        let add_wt = |name: &str, branch: &str| {
            let dir = wt_root.join(name);
            git(&repo, &["worktree", "add", "-b", branch, dir.to_str().expect("utf8")]);
            std::fs::create_dir_all(dir.join("target")).expect("create wt target");
            dir
        };
        let dirty_wt = add_wt("dirty-merged", "branch-dirty");
        std::fs::write(dirty_wt.join("dirty.txt"), "uncommitted").expect("write dirty file");

        let unmerged_wt = add_wt("clean-unmerged", "branch-unmerged");
        std::fs::write(unmerged_wt.join("feature.txt"), "work").expect("write feature");
        git(&unmerged_wt, &["add", "feature.txt"]);
        git(&unmerged_wt, &["commit", "-m", "unmerged work"]);

        let busy_wt = add_wt("clean-merged-busy", "branch-busy");
        std::fs::write(busy_wt.join("busy-merged.txt"), "done").expect("write busy-merged");
        git(&busy_wt, &["add", "busy-merged.txt"]);
        git(&busy_wt, &["commit", "-m", "busy branch work"]);
        git(&repo, &["merge", "--no-ff", "branch-busy", "-m", "merge branch-busy"]);
        let busy_lock = busy_wt.join("target/.cargo-lock");
        std::fs::write(&busy_lock, "").expect("create busy lock");
        let mut holder = Command::new("bash")
            // Hold the lock until killed below (`exec` keeps the holder's PID); macOS `lsof +D`
            // scans are slow enough to outlast a short fixed sleep.
            .args(["-c", "exec 3<\"$1\"; exec sleep 900", "_", busy_lock.to_str().expect("utf8")])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn fd holder");
        std::thread::sleep(std::time::Duration::from_millis(150));

        let idle_wt = add_wt("clean-merged-idle", "branch-idle");
        std::fs::write(idle_wt.join("idle-merged.txt"), "done").expect("write idle-merged");
        git(&idle_wt, &["add", "idle-merged.txt"]);
        git(&idle_wt, &["commit", "-m", "idle branch work"]);
        git(&repo, &["merge", "--no-ff", "branch-idle", "-m", "merge branch-idle"]);

        let fresh_wt = add_wt("clean-fresh-unstarted", "branch-fresh");

        // Default minimum age (3600s) protects newly merged worktrees as well as unstarted ones (CB-1951).
        let default_dry_out = Command::new("bash").arg(&script).current_dir(&repo).output().expect("run default dry-run");
        let default_dry_stdout = String::from_utf8_lossy(&default_dry_out.stdout);
        assert!(default_dry_out.status.success(), "default dry-run failed: {}", String::from_utf8_lossy(&default_dry_out.stderr));
        assert!(
            default_dry_stdout.contains("[keep fresh (no commits)] clean-fresh-unstarted (branch-fresh)"),
            "default dry-run must keep unstarted worktree:\n{default_dry_stdout}"
        );
        assert!(
            default_dry_stdout.contains("[keep recent (<3600s)] clean-merged-idle (branch-idle)"),
            "default dry-run must keep recently created merged worktree:\n{default_dry_stdout}"
        );

        let dry_out = Command::new("bash").arg(&script).current_dir(&repo).env("CURVEBOOK_WORKTREE_MIN_AGE_SECS", "0").output().expect("run dry-run");
        let dry_stdout = String::from_utf8_lossy(&dry_out.stdout);
        assert!(dry_out.status.success(), "dry-run failed: {}", String::from_utf8_lossy(&dry_out.stderr));
        for needle in [
            "[skip non-worktree] scratch-folder",
            "[keep target] dirty-merged/target",
            "[keep target] clean-unmerged/target",
            "[keep target] clean-fresh-unstarted/target",
            "[keep fresh (no commits)] clean-fresh-unstarted (branch-fresh)",
            "[keep busy target] clean-merged-busy/target",
            "[would clean target] clean-merged-idle/target",
            "[would remove merged worktree] clean-merged-idle",
        ] {
            assert!(dry_stdout.contains(needle), "dry-run missing `{needle}`:\n{dry_stdout}");
        }

        // When lsof is unavailable, idle state cannot be established and target must be retained.
        let bin_no_lsof = base.join("bin-no-lsof");
        std::fs::create_dir_all(&bin_no_lsof).expect("create bin-no-lsof");
        for tool in ["git", "basename", "du", "cut", "rm", "sed", "tr", "bash"] {
            if let Ok(out) = Command::new("which").arg(tool).output()
                && out.status.success()
            {
                let src = String::from_utf8_lossy(&out.stdout).trim().to_owned();
                if !src.is_empty() {
                    let _ = std::os::unix::fs::symlink(src, bin_no_lsof.join(tool));
                }
            }
        }
        let unverified_out = Command::new("bash")
            .arg(&script)
            .arg("--apply")
            .current_dir(&repo)
            .env("PATH", &bin_no_lsof)
            .env("CURVEBOOK_WORKTREE_MIN_AGE_SECS", "0")
            .output()
            .expect("run apply without lsof");
        let unverified_stdout = String::from_utf8_lossy(&unverified_out.stdout);
        assert!(unverified_out.status.success(), "apply without lsof failed: {}", String::from_utf8_lossy(&unverified_out.stderr));
        assert!(
            unverified_stdout.contains("[keep target (idle state unverified)] clean-merged-idle/target"),
            "unverified output:\n{unverified_stdout}"
        );
        assert!(idle_wt.join("target").exists(), "idle target must be retained when idle state cannot be verified");

        // Now run --apply with normal PATH and MIN_AGE_SECS=0: only clean-merged-idle is removed.
        let apply_out = Command::new("bash")
            .arg(&script)
            .arg("--apply")
            .current_dir(&repo)
            .env("CURVEBOOK_WORKTREE_MIN_AGE_SECS", "0")
            .output()
            .expect("run apply");
        let apply_stdout = String::from_utf8_lossy(&apply_out.stdout);
        let _ = holder.kill();
        let _ = holder.wait();
        assert!(apply_out.status.success(), "apply failed: {}", String::from_utf8_lossy(&apply_out.stderr));
        for needle in ["[cleaned target] clean-merged-idle/target", "[removed merged worktree] clean-merged-idle"] {
            assert!(apply_stdout.contains(needle), "apply missing `{needle}`:\n{apply_stdout}");
        }
        for (path, label) in [
            (scratch.join("target/artifact"), "scratch folder must not be touched"),
            (dirty_wt.join("target"), "dirty worktree target must be retained"),
            (unmerged_wt.join("target"), "unmerged worktree target must be retained"),
            (fresh_wt.join("target"), "fresh unstarted worktree target must be retained"),
            (busy_wt.join("target"), "busy worktree target must be retained"),
        ] {
            assert!(path.exists(), "{label}");
        }
        assert!(!idle_wt.exists(), "clean merged idle worktree should be removed");
    }
}
