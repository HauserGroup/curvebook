//! `xtask` security, cleanroom, brand, license, and policy-gate regression tests.

use super::common::{TempDirGuard, run_xtask, workspace_root};
use std::fs;
use std::path::{Path, PathBuf};

#[test]
fn fa_x3_06_secrets_prints_workspace_tracked_plus_untracked_count_and_passes() -> Result<(), String> {
    let out = run_xtask(&["secrets"], &[])?;
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("tracked + untracked") && !stdout.contains("across 0 "), "unexpected secrets summary line: {stdout}");
    Ok(())
}

#[test]
fn fa_sec22_15_workflows_enforces_require_workflow_lint_and_partial_linter_parity() -> Result<(), String> {
    let empty_bin = TempDirGuard::new("empty-bin")?;
    let empty_str = empty_bin.path.to_str().ok_or_else(|| String::from("non-utf8 temp dir"))?;
    let out = run_xtask(&["workflows"], &[("CI", Some("false")), ("CURVEBOOK_REQUIRE_WORKFLOW_LINT", Some("1")), ("PATH", Some(empty_str))])?;
    assert!(!out.status.success(), "CURVEBOOK_REQUIRE_WORKFLOW_LINT=1 must fail when linters are missing");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("CURVEBOOK_REQUIRE_WORKFLOW_LINT=1"), "expected explicit require-lint error, got: {err}");

    // Partial-linter parity: create a mock `shellcheck` stub without `actionlint`;
    // `workflows` must fail rather than passing green while silently skipping `actionlint`.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;

        let partial_bin = TempDirGuard::new("partial-bin")?;
        let sc_stub = partial_bin.path.join("shellcheck");
        fs::write(&sc_stub, "#!/bin/sh\nexit 0\n").map_err(|e| format!("write stub: {e}"))?;
        let mut perms = fs::metadata(&sc_stub).map_err(|e| format!("stat stub: {e}"))?.permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&sc_stub, perms).map_err(|e| format!("chmod stub: {e}"))?;
        let partial_str = partial_bin.path.to_str().ok_or_else(|| String::from("non-utf8 stub dir"))?;

        let partial = run_xtask(&["workflows"], &[("CI", Some("false")), ("CURVEBOOK_REQUIRE_WORKFLOW_LINT", None), ("PATH", Some(partial_str))])?;
        assert!(!partial.status.success(), "partial linter run must fail when actionlint is absent");
        let p_err = String::from_utf8_lossy(&partial.stderr);
        assert!(p_err.contains("actionlint"), "expected missing actionlint diagnostic: {p_err}");
    }
    Ok(())
}

#[test]
fn fa_sec22_14_licenses_html_atomic_output_succeeds_offline() -> Result<(), String> {
    let dir = TempDirGuard::new("lic-html")?;
    let out_html = dir.path.join("nested/THIRD-PARTY-LICENSES.html");
    let out_str = out_html.to_str().ok_or_else(|| String::from("non-utf8 path"))?;
    let out = run_xtask(&["licenses", "--html", out_str], &[("CI", Some("false")), ("CARGO_NET_OFFLINE", Some("true"))])?;
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let html = fs::read_to_string(&out_html).map_err(|e| format!("read {}: {e}", out_html.display()))?;
    assert!(html.contains("<!DOCTYPE html>"), "missing HTML5 doctype");
    assert!(html.contains("CurveBook — Third-Party Software Licenses"));
    assert!(html.contains("License overview"));
    assert!(html.contains("<section class=\"license-block\""));
    assert!(html.contains("<pre class=\"license-text\">"));
    assert!(html.contains("serde "), "expected third-party crate list in generated license HTML");
    assert!(html.contains("Permission is hereby granted, free of charge"));
    Ok(())
}

#[test]
fn fa_x3_05_06_live_policy_gates_pass_and_ci_rs_hardening_present() -> Result<(), String> {
    let root = workspace_root()?;
    let ci_rs = fs::read_to_string(root.join("xtask/src/ci.rs")).map_err(|e| format!("read ci.rs: {e}"))?;
    assert!(ci_rs.contains("binary(anova_and_1m_perf)"), "FA-X3-05 filter term missing from ci.rs");
    assert!(ci_rs.contains("workflows::is_ci_env()"), "FA-X3-06 non-full-gates CI guard missing from ci.rs");

    // Per R0.32, do not re-run full live-repository scans inside xtask integration tests
    // (the `ci policy` stage already runs every live gate once per revision). Instead,
    // verify `ci.rs::policy` wires every required gate and smoke-test fast CLI dispatch.
    for required_call in [
        "assets::run(root)?;",
        "brands::run(root)?;",
        "cleanroom::run(root)?;",
        "cmd_layers(root)?;",
        "secrets::run(root)?;",
        "licenses::run(root, &[])?;",
        "telemetry::run(root, &[])?;",
        "workflows::run(root, &[])?;",
        "pending::run_count(root)?;",
        "status::run(root)",
    ] {
        assert!(ci_rs.contains(required_call), "ci.rs::policy missing required gate call `{required_call}`");
    }

    for args in [&["assets"][..], &["pending", "--count"][..]] {
        let out = run_xtask(args, &[])?;
        assert!(
            out.status.success(),
            "`xtask {}` failed:\nstdout: {}\nstderr: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr),
        );
    }
    Ok(())
}

#[cfg(any(unix, feature = "docs-site"))]
use super::common::TempDirGuard as ScratchDir;
use super::common::run_xtask_in;
#[cfg(unix)]
use super::common::{build_ustar_header, gzip_stored};

#[cfg(unix)]
#[test]
fn fa_sec23_01_release_scan_rejects_tar_symlink_hardlink_and_never_executes_elf_appimage() -> Result<(), String> {
    let root = workspace_root()?;
    let fx = ScratchDir::new("sec23-01")?;

    // 1. Symlink inside `.tar.gz` must be rejected by verbose listing BEFORE extraction.
    let sym_dir = fx.path.join("sym-tar");
    fs::create_dir_all(&sym_dir).map_err(|e| e.to_string())?;
    let mut tar_sym = Vec::new();
    tar_sym.extend_from_slice(&build_ustar_header("usr/bin/curvebook", b'0', 5, "")?);
    let mut payload = b"clean".to_vec();
    payload.resize(512, 0);
    tar_sym.extend_from_slice(&payload);
    tar_sym.extend_from_slice(&build_ustar_header("usr/bin/link", b'2', 0, "/etc/passwd")?);
    tar_sym.resize(tar_sym.len() + 1024, 0);
    let sym_tgz = gzip_stored(&tar_sym);
    fs::write(sym_dir.join("curvebook-0.1.0-linux-x86_64.tar.gz"), &sym_tgz).map_err(|e| e.to_string())?;
    let sym_sums = format!("{}  curvebook-0.1.0-linux-x86_64.tar.gz\n", curvebook_platform::sha256::sha256_hex(&sym_tgz));
    fs::write(sym_dir.join("SHA256SUMS.txt"), sym_sums).map_err(|e| e.to_string())?;

    let sym_out = run_xtask_in(&root, &["release-scan", sym_dir.to_str().ok_or("utf8")?], &[])?;
    assert!(!sym_out.status.success(), "symlink inside .tar.gz must fail release-scan");
    let sym_err = String::from_utf8_lossy(&sym_out.stderr);
    assert!(sym_err.contains("symbolic link"), "expected verbose symlink rejection, got: {sym_err}");

    // 2. Hardlink inside `.tar.gz` must also be rejected BEFORE extraction.
    let hard_dir = fx.path.join("hard-tar");
    fs::create_dir_all(&hard_dir).map_err(|e| e.to_string())?;
    let mut tar_hard = Vec::new();
    tar_hard.extend_from_slice(&build_ustar_header("usr/bin/curvebook", b'0', 5, "")?);
    tar_hard.extend_from_slice(&payload);
    tar_hard.extend_from_slice(&build_ustar_header("usr/bin/hard", b'1', 0, "/etc/passwd")?);
    tar_hard.resize(tar_hard.len() + 1024, 0);
    let hard_tgz = gzip_stored(&tar_hard);
    fs::write(hard_dir.join("curvebook-0.1.0-linux-x86_64.tar.gz"), &hard_tgz).map_err(|e| e.to_string())?;
    let hard_sums = format!("{}  curvebook-0.1.0-linux-x86_64.tar.gz\n", curvebook_platform::sha256::sha256_hex(&hard_tgz));
    fs::write(hard_dir.join("SHA256SUMS.txt"), hard_sums).map_err(|e| e.to_string())?;

    let hard_out = run_xtask_in(&root, &["release-scan", hard_dir.to_str().ok_or("utf8")?], &[])?;
    assert!(!hard_out.status.success(), "hardlink inside .tar.gz must fail release-scan");
    let hard_err = String::from_utf8_lossy(&hard_out.stderr);
    assert!(hard_err.contains("hard link"), "expected verbose hardlink rejection, got: {hard_err}");

    // 3. Untrusted ELF `.AppImage` without embedded SquashFS must fail closed WITHOUT executing the binary!
    let app_dir = fx.path.join("elf-appimage");
    fs::create_dir_all(&app_dir).map_err(|e| e.to_string())?;
    let app_bytes = b"\x7fELF\x02\x01\x01\x00#!/bin/sh\necho SHOULD_NEVER_RUN >&2\nexit 0\n";
    fs::write(app_dir.join("curvebook-0.1.0-linux-x86_64.AppImage"), app_bytes).map_err(|e| e.to_string())?;
    let app_sums = format!("{}  curvebook-0.1.0-linux-x86_64.AppImage\n", curvebook_platform::sha256::sha256_hex(app_bytes));
    fs::write(app_dir.join("SHA256SUMS.txt"), app_sums).map_err(|e| e.to_string())?;

    let app_out = run_xtask_in(&root, &["release-scan", app_dir.to_str().ok_or("utf8")?], &[])?;
    assert!(!app_out.status.success(), "ELF AppImage without SquashFS must fail closed");
    let app_err = String::from_utf8_lossy(&app_out.stderr);
    assert!(app_err.contains("execution is disabled"), "expected disabled AppImage execution error, got: {app_err}");

    Ok(())
}

#[test]
fn fa_sec23_06_07_09_15_16_packaging_and_manifest_contracts_hold() -> Result<(), String> {
    let root = workspace_root()?;

    // FA-SEC23-16: Root Cargo.toml members must not duplicate crates/platform.
    let root_cargo = fs::read_to_string(root.join("Cargo.toml")).map_err(|e| e.to_string())?;
    let members_line = root_cargo.lines().find(|l| l.trim_start().starts_with("members =")).ok_or("missing members line in Cargo.toml")?;
    assert!(
        !members_line.contains("\"crates/platform\""),
        "Cargo.toml must not redundantly list \"crates/platform\" alongside \"crates/*\": {members_line}"
    );

    // FA-SEC23-06: ATTRIBUTION.md staged in packaging/env.sh, package.ps1, and bundle.rs (+ THIRD-PARTY-LICENSES.html in bundle.rs).
    let env_sh = fs::read_to_string(root.join("packaging/env.sh")).map_err(|e| e.to_string())?;
    assert!(env_sh.contains("ATTRIBUTION.md"), "packaging/env.sh missing ATTRIBUTION.md");
    let win_pkg = fs::read_to_string(root.join("packaging/windows/package.ps1")).map_err(|e| e.to_string())?;
    assert!(win_pkg.contains("ATTRIBUTION.md"), "package.ps1 missing ATTRIBUTION.md");
    let bundle_rs = fs::read_to_string(root.join("xtask/src/bundle.rs")).map_err(|e| e.to_string())?;
    assert!(bundle_rs.contains("ATTRIBUTION.md"), "bundle.rs missing ATTRIBUTION.md");
    assert!(bundle_rs.contains("THIRD-PARTY-LICENSES.html"), "bundle.rs missing THIRD-PARTY-LICENSES.html");
    assert!(bundle_rs.contains("\"--locked\""), "bundle.rs must pass --locked to cargo build");

    // FA-SEC23-07: linux package.sh performs zero external network downloads (no appimagetool/curl) and bundles install/uninstall scripts.
    let linux_pkg = fs::read_to_string(root.join("packaging/linux/package.sh")).map_err(|e| e.to_string())?;
    assert!(!linux_pkg.contains("curl "), "packaging/linux/package.sh must not download external tools over the network");
    assert!(!linux_pkg.contains("appimagetool"), "packaging/linux/package.sh must not reference retired appimagetool");
    assert!(
        linux_pkg.contains("install.sh") && linux_pkg.contains("uninstall.sh"),
        "packaging/linux/package.sh must stage install.sh and uninstall.sh"
    );

    assert!(!root.join("packaging/macos/import-cert.sh").exists(), "orphaned packaging/macos/import-cert.sh must stay deleted (CB-315 / CB-354)");
    let release_yml = fs::read_to_string(root.join(".github/workflows/release.yml")).map_err(|e| e.to_string())?;
    assert!(release_yml.contains("cleanup_keychain()"), "release.yml macos-sign must define cleanup_keychain()");
    assert!(release_yml.contains("trap cleanup_keychain EXIT"), "release.yml macos-sign must clean cert & keychain on EXIT");
    assert!(
        release_yml.contains("(umask 077 && printf '%s' \"$APPLE_CERTIFICATE\" | base64 --decode > \"$cert\")"),
        "release.yml macos-sign must decode cert.p12 under umask 077"
    );
    assert!(release_yml.contains("security lock-keychain \"$kc\""), "release.yml macos-sign must lock temporary keychain on cleanup");
    assert!(release_yml.contains("security delete-keychain \"$kc\""), "release.yml macos-sign must delete temporary keychain on cleanup");

    // FA-SEC23-16: macOS package.sh guards $# -ge 2 on --arch.
    let macos_pkg = fs::read_to_string(root.join("packaging/macos/package.sh")).map_err(|e| e.to_string())?;
    assert!(macos_pkg.contains("$# -ge 2"), "macos/package.sh must check $# -ge 2 for --arch");

    // FA-SEC23-09: sign.ps1 has RequireSigning and avoids `/p` / secret argv exposure; package.ps1 validates MZ/PE and +build.
    let win_sign = fs::read_to_string(root.join("packaging/windows/sign.ps1")).map_err(|e| e.to_string())?;
    assert!(win_sign.contains("$RequireSigning"), "sign.ps1 must support -RequireSigning");
    assert!(win_sign.contains("CURVEBOOK_REQUIRE_WINDOWS_SIGNING"));
    assert!(!win_sign.contains("'/p'"), "sign.ps1 must not expose PFX password via `/p` argv");
    assert!(win_sign.contains("'/sha1'"), "sign.ps1 must sign via cert store thumbprint");
    assert!(win_sign.contains("'env:CURVEBOOK_JSIGN_STOREPASS'"), "sign.ps1 must pass Certum credentials to Jsign via env: rather than argv");
    assert!(win_sign.contains("::add-mask::$seed"), "sign.ps1 must mask the normalized Certum TOTP seed in CI logs (CB-623)");
    assert!(win_sign.contains("::add-mask::$storePassValue"), "sign.ps1 must mask the combined Certum email|seed string in CI logs (CB-623)");
    assert!(win_sign.contains("TimeStamperCertificate"), "sign.ps1 must verify RFC 3161 timestamping");
    assert!(win_pkg.contains("'CERTUM_TOTP_SECRET'"), "package.ps1 must scrub CERTUM_TOTP_SECRET around cargo build and after signing");
    assert!(win_pkg.contains("CURVEBOOK_JSIGN_CACHE_DIR"), "package.ps1 must confine and clean up Jsign's token cache");
    assert!(win_pkg.contains("($Version -split '[-+]')[0]"), "package.ps1 must strip both -prerelease and +build metadata");
    assert!(win_pkg.contains("0x4D") && win_pkg.contains("0x5A") && win_pkg.contains("0x50") && win_pkg.contains("0x45"));

    // FA-SEC23-10: icons.sh uses --locked.
    let icons_sh = fs::read_to_string(root.join("packaging/icons.sh")).map_err(|e| e.to_string())?;
    assert!(icons_sh.contains("cargo run --locked -p xtask -- ico"));

    Ok(())
}

#[test]
fn fa_sec23_10_16_x3_03_05_ci_workflows_hardening_holds() -> Result<(), String> {
    let root = workspace_root()?;
    let setup = fs::read_to_string(root.join(".github/actions/ci-setup/action.yml")).map_err(|e| e.to_string())?;
    assert!(setup.contains("--proto '=https' --proto-redir '=https'"));
    assert!(setup.contains("poppler-utils"));
    assert!(setup.contains("install-pdf-qa"));

    let ci = fs::read_to_string(root.join(".github/workflows/ci.yml")).map_err(|e| e.to_string())?;
    assert!(ci.contains("install-pdf-qa: ${{ matrix.stage == 'tests' && 'true' || 'false' }}"));

    let rel = fs::read_to_string(root.join(".github/workflows/release.yml")).map_err(|e| e.to_string())?;
    assert!(rel.contains("cargo run --locked -p xtask -- contributors"));
    assert!(rel.contains("r15_2_gonogo_1m_column_matched_benchmark_release -- --ignored"));
    assert!(rel.contains("-RequireSigning"));
    assert!(rel.contains("gh release delete-asset"));

    Ok(())
}

#[test]
fn fa_sec23_11_macos_entitlements_hardened() -> Result<(), String> {
    let root = workspace_root()?;

    // macOS entitlements drop network.client on zero-telemetry desktop app.
    let ent = fs::read_to_string(root.join("packaging/macos/entitlements.plist")).map_err(|e| e.to_string())?;
    assert!(!ent.contains("com.apple.security.network.client"));

    Ok(())
}

#[cfg(feature = "docs-site")]
#[test]
fn fa_sec23_08_docs_site_fails_on_missing_image_and_mcp_broken_link() -> Result<(), String> {
    let root = workspace_root()?;

    // Build a minimal workspace copy mirroring docs/ enough to trigger broken link/image in docs-site.
    let fx = ScratchDir::new("docs-site-sec23-08")?;
    let sim = &fx.path;
    for file in ["AGENTS.md", "NOTICE", "README.md", "SECURITY.md", "Cargo.toml", "ASSETS.md", "ATTRIBUTION.md"] {
        fs::copy(root.join(file), sim.join(file)).map_err(|e| format!("copy {file}: {e}"))?;
    }
    copy_dir_tree(&root.join("docs"), &sim.join("docs"))?;
    copy_dir_tree(&root.join("assets"), &sim.join("assets"))?;
    copy_dir_tree(&root.join("crates"), &sim.join("crates"))?;

    // 1. Missing image in markdown must fail (never silently substitute curvebook.png).
    let graphs_md = sim.join("docs/reference/graphs.md");
    let orig_graphs = fs::read_to_string(&graphs_md).map_err(|e| e.to_string())?;
    fs::write(&graphs_md, format!("{orig_graphs}\n![Broken](../images/does-not-exist-404.png)\n")).map_err(|e| e.to_string())?;
    let out_dir_1 = sim.join("out1");
    let res1 = super::common::run_xtask_in(
        sim,
        &["docs-site", "--check", "--output", out_dir_1.to_str().ok_or("utf8")?],
        &[("CURVEBOOK_DOCS_SITE_ROOT", Some(sim.to_str().ok_or("utf8")?))],
    )?;
    assert!(!res1.status.success(), "missing markdown image must fail docs-site");
    let err1 = String::from_utf8_lossy(&res1.stderr);
    assert!(err1.contains("does-not-exist-404.png"), "unexpected error: {err1}");
    fs::write(&graphs_md, orig_graphs).map_err(|e| e.to_string())?;

    // 2. Broken relative link inside docs/mcp-for-beginners.md must fail.
    let mcp_md = sim.join("docs/mcp-for-beginners.md");
    let orig_mcp = fs::read_to_string(&mcp_md).map_err(|e| e.to_string())?;
    fs::write(&mcp_md, format!("{orig_mcp}\nSee [Broken](../MISSING_REPO_DOC.md).\n")).map_err(|e| e.to_string())?;
    let out_dir_2 = sim.join("out2");
    let res2 = super::common::run_xtask_in(
        sim,
        &["docs-site", "--check", "--output", out_dir_2.to_str().ok_or("utf8")?],
        &[("CURVEBOOK_DOCS_SITE_ROOT", Some(sim.to_str().ok_or("utf8")?))],
    )?;
    assert!(!res2.status.success(), "broken relative link in mcp-for-beginners.md must fail docs-site");
    let err2 = String::from_utf8_lossy(&res2.stderr);
    assert!(err2.contains("MISSING_REPO_DOC.md"), "unexpected error: {err2}");

    Ok(())
}

#[cfg(feature = "docs-site")]
fn copy_dir_tree(src: &Path, dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| e.to_string())?;
    for entry in fs::read_dir(src).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let Ok(ft) = entry.file_type() else { continue };
        if ft.is_symlink() {
            continue;
        }
        let s = entry.path();
        let d = dst.join(entry.file_name());
        if ft.is_dir() {
            if entry.file_name() == "target" {
                continue;
            }
            copy_dir_tree(&s, &d)?;
        } else if ft.is_file() {
            fs::copy(&s, &d).map_err(|e| format!("copy {}: {e}", s.display()))?;
        }
    }
    Ok(())
}

#[test]
fn fa_sec23_12_14_stats_exact_and_remediated_xtask_platform_hygiene() -> Result<(), String> {
    let root = workspace_root()?;

    // FA-SEC23-12: `cargo xtask stats --exact` produces exact `sloc` column.
    let out = run_xtask_in(&root, &["stats", "--exact"], &[])?;
    assert!(out.status.success(), "stats --exact failed: {}", String::from_utf8_lossy(&out.stderr));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("sloc"), "stats --exact should output `sloc` column: {stdout}");

    // FA-SEC23-14: remediated xtask modules avoid raw std::fs::write and std::process::Command in non-test code.
    for rel in [
        "xtask/src/bundle.rs",
        "xtask/src/commands.rs",
        "xtask/src/contributors.rs",
        "xtask/src/corpus.rs",
        "xtask/src/coverage.rs",
        "xtask/src/ico.rs",
        "xtask/src/schemas.rs",
        "xtask/src/screenshots.rs",
        "xtask/src/docs_site/mod.rs",
        "xtask/src/docs_site/atom.rs",
        "xtask/src/docs_site/verify/mod.rs",
        "xtask/src/docs_site/verify/html_audit.rs",
        "xtask/src/docs_site/verify/snapshots.rs",
        "xtask/src/docs_site/verify/coverage.rs",
        "xtask/src/docs_site/verify/readability.rs",
    ] {
        let src = fs::read_to_string(root.join(rel)).map_err(|e| format!("read {rel}: {e}"))?;
        let non_test = src.split("#[cfg(test)]").next().unwrap_or(&src);
        assert!(!non_test.contains("std::fs::write("), "{rel} still has non-test std::fs::write(");
        assert!(!non_test.contains("fs::write("), "{rel} still has non-test fs::write(");
        assert!(!non_test.contains("std::process::Command"), "{rel} still uses std::process::Command");
        let has_bare_cmd_new = non_test
            .match_indices("Command::new(")
            .any(|(idx, _)| idx == 0 || (!non_test.as_bytes()[idx - 1].is_ascii_alphanumeric() && non_test.as_bytes()[idx - 1] != b'_'));
        assert!(!has_bare_cmd_new, "{rel} still has bare Command::new(");
    }

    Ok(())
}

#[test]
fn workspace_manifest_dependency_hygiene_holds() -> Result<(), String> {
    let root = workspace_root()?;

    // 1. `egui_extras` must not appear in root Cargo.toml, crates/ui-egui/Cargo.toml, or Cargo.lock.
    for rel in ["Cargo.toml", "crates/ui-egui/Cargo.toml", "Cargo.lock"] {
        let content = fs::read_to_string(root.join(rel)).map_err(|e| format!("read {rel}: {e}"))?;
        assert!(!content.contains("egui_extras"), "{rel} must not reference removed dependency `egui_extras`");
    }

    // 2. `crates/mcp/Cargo.toml` must not depend on `curvebook-chart`.
    let mcp_cargo = fs::read_to_string(root.join("crates/mcp/Cargo.toml")).map_err(|e| format!("read crates/mcp/Cargo.toml: {e}"))?;
    assert!(!mcp_cargo.contains("curvebook-chart"), "crates/mcp/Cargo.toml must not depend on unused `curvebook-chart`");

    // 3. `apps/curvebook/Cargo.toml` must not declare direct `egui =`, `curvebook-pdf`, or `curvebook-svg`.
    let app_cargo = fs::read_to_string(root.join("apps/curvebook/Cargo.toml")).map_err(|e| format!("read apps/curvebook/Cargo.toml: {e}"))?;
    assert!(!app_cargo.contains("curvebook-pdf"), "apps/curvebook/Cargo.toml must not declare direct `curvebook-pdf` dependency");
    assert!(!app_cargo.contains("curvebook-svg"), "apps/curvebook/Cargo.toml must not declare direct `curvebook-svg` dependency");
    for line in app_cargo.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('#') {
            continue;
        }
        assert!(
            !trimmed.starts_with("egui =") && !trimmed.starts_with("egui."),
            "apps/curvebook/Cargo.toml must not declare direct `egui` dependency: {trimmed}"
        );
    }

    Ok(())
}

#[cfg(unix)]
use std::process::Command;

fn collect_rs_files(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    for entry in fs::read_dir(dir).map_err(|e| format!("read_dir {}: {e}", dir.display()))? {
        let path = entry.map_err(|e| format!("read_dir entry in {}: {e}", dir.display()))?.path();
        if path.is_dir() {
            collect_rs_files(&path, out)?;
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
    Ok(())
}

#[test]
fn r2_s13_01_release_workflow_pins_license_tools_and_html_includes_full_texts() {
    let root = workspace_root().unwrap();
    let release = fs::read_to_string(root.join(".github/workflows/release.yml")).unwrap();
    let ci_setup = fs::read_to_string(root.join(".github/actions/ci-setup/action.yml")).unwrap();
    assert!(release.contains("uses: ./.github/actions/ci-setup"));
    assert!(release.contains("install-deny: 'true'"));
    assert!(release.contains("install-about: 'true'"));
    assert!(ci_setup.contains("cargo-deny-0.20.2-x86_64-unknown-linux-musl.tar.gz"));
    assert!(ci_setup.contains("cargo-about-0.9.3-x86_64-unknown-linux-musl.tar.gz"));
    assert!(ci_setup.contains("sha256sum --check"));
    assert!(release.contains("cargo deny check licenses"));
    assert!(release.contains("cargo about generate about.hbs -o licenses/THIRD-PARTY-LICENSES.html"));
    assert!(release.contains("CI: \"true\""));
    assert!(!release.contains("out=\"$(cargo xtask licenses --html)\""));

    // Template contract check; live offline `cargo about generate` full-text rendering is covered
    // once in `audit_p9_sec22::fa_sec22_14_licenses_html_atomic_output_succeeds_offline`.
    let template = fs::read_to_string(root.join("about.hbs")).unwrap();
    assert!(template.contains("CurveBook — Third-Party Software Licenses"));
    assert!(template.contains("License overview"));
    assert!(template.contains("<pre class=\"license-text\">{{text}}</pre>"));
}

#[test]
fn r2_s13_02_release_workflow_freebsd_and_all_jobs_avoid_script_injection() {
    let root = workspace_root().unwrap();
    let release = fs::read_to_string(root.join(".github/workflows/release.yml")).unwrap();
    let envs_line = release.lines().map(str::trim).find(|l| l.starts_with("envs:")).unwrap_or("");
    assert!(envs_line.contains("CURVEBOOK_VERSION"), "FreeBSD envs line must forward CURVEBOOK_VERSION: {envs_line}");
    assert!(!envs_line.contains("${{"), "FreeBSD envs line must not interpolate expressions: {envs_line}");
    assert!(release.contains("version: ${{ steps.version_parity.outputs.version }}"));
    assert!(release.contains("CURVEBOOK_VERSION: ${{ needs.git-sources.outputs.version }}"));
    assert!(!release.contains("CURVEBOOK_VERSION=\"${{ inputs.version }}\""));
    assert!(!release.contains("nfpm_arch=\"${{"));

    let out = run_xtask(&["telemetry"], &[]).unwrap();
    assert!(out.status.success(), "telemetry failed: {}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn r2_s13_03_release_workflow_enforces_semver_parity_and_draft_guard() {
    let root = workspace_root().unwrap();
    let release = fs::read_to_string(root.join(".github/workflows/release.yml")).unwrap();
    let check_draft = fs::read_to_string(root.join("packaging/check-draft-binding.sh")).unwrap();
    assert!(release.contains("Validate release version parity"));
    assert!(release.contains("disagrees with Cargo.toml version"));
    assert!(!release.contains("if gh release view \"$tag\""), "release.yml must not mask gh release view errors");
    assert!(!release.contains("releases/tags/"), "release.yml must not query /releases/tags/ (404s on draft releases)");
    assert!(!check_draft.contains("if gh release view \"$tag\""), "check-draft-binding.sh must not mask gh release view errors");
    assert!(!check_draft.contains("releases/tags/"), "check-draft-binding.sh must not query /releases/tags/ (404s on draft releases)");
    assert_eq!(
        release.matches("./packaging/check-draft-binding.sh").count(),
        2,
        "release.yml must invoke ./packaging/check-draft-binding.sh before attestation and before upload"
    );
    assert!(
        check_draft.contains("gh api --paginate \"repos/${GITHUB_REPOSITORY}/releases\""),
        "check-draft-binding.sh must query paginated repo releases"
    );
    assert!(check_draft.contains("select(.tag_name == $tag)"), "check-draft-binding.sh must filter paginated releases by exact tag_name");
    assert!(check_draft.contains("expected at most 1 GitHub Release for tag"), "check-draft-binding.sh must reject >1 matching releases");
    assert!(check_draft.contains("refusing to overwrite already-published release"));
}

#[test]
fn r2_s13_04_all_workflows_pin_40_char_shas_and_verify_tool_checksums() {
    let root = workspace_root().unwrap();
    let wf_dir = root.join(".github/workflows");
    let mut checked = 0usize;
    let mut files = fs::read_dir(wf_dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().and_then(|e| e.to_str()) == Some("yml"))
        .collect::<Vec<_>>();
    let actions_dir = root.join(".github/actions");
    for entry in fs::read_dir(&actions_dir).unwrap() {
        let action_yml = entry.unwrap().path().join("action.yml");
        if action_yml.is_file() {
            files.push(action_yml);
        }
    }
    for path in files {
        checked += 1;
        let text = fs::read_to_string(&path).unwrap();
        for (idx, line) in text.lines().enumerate() {
            let trimmed = line.split('#').next().unwrap_or("").trim();
            let after_dash = trimmed.trim_prefix('-').trim_start();
            if let Some(uses_rhs) = after_dash.strip_prefix("uses:") {
                let spec = uses_rhs.trim();
                if spec.starts_with("./") {
                    // Local actions and reusable workflows are pinned by the checkout revision;
                    // their files are in `files` too, so their external actions and tool
                    // checksums are audited in the same loop rather than bypassed.
                    if spec.starts_with("./.github/actions/") {
                        assert!(root.join(spec).join("action.yml").is_file(), "missing local action `{spec}/action.yml` in {}", path.display());
                    } else if spec.starts_with("./.github/workflows/") {
                        assert!(root.join(spec).is_file(), "missing local workflow `{spec}` in {}", path.display());
                    } else {
                        panic!("unexpected local action or workflow `{spec}` in {}", path.display());
                    }
                    continue;
                }
                let split = spec.split_once('@');
                assert!(split.is_some(), "{}:{}: missing `@sha` in `{spec}`", path.display(), idx + 1);
                let sha = split.unwrap().1;
                assert_eq!(sha.len(), 40, "{}:{}: `{spec}` not 40-char SHA", path.display(), idx + 1);
                assert!(sha.bytes().all(|b| b.is_ascii_hexdigit()), "{}:{}: invalid hex in `{spec}`", path.display(), idx + 1);
            }
        }
    }
    assert!(checked >= 5);

    let ci = fs::read_to_string(root.join(".github/workflows/ci.yml")).unwrap();
    let setup = fs::read_to_string(root.join(".github/actions/ci-setup/action.yml")).unwrap();
    assert!(ci.contains("uses: ./.github/actions/ci-setup"));
    assert!(!ci.contains("download-actionlint.bash") && !setup.contains("download-actionlint.bash"));
    assert!(setup.contains("8aca8db96f1b94770f1b0d72b6dddcb1ebb8123cb3712530b08cc387b349a3d8"));
    assert!(setup.contains("cargo-nextest-0.9.152-x86_64-unknown-linux-gnu.tar.gz"));
    assert!(setup.contains("d039b43c3e0958441b6ad0a39c8884d018b3d2e8fb9928f209074b1100b5e17a"));
    assert!(setup.contains("rm -f \"$tarball\""));
    assert!(setup.contains("reclaim-disk"));
    let release = fs::read_to_string(root.join(".github/workflows/release.yml")).unwrap();
    assert!(!release.contains("nfpm"), "nfpm must be removed from release.yml under R0.28");
    let linux_pkg = fs::read_to_string(root.join("packaging/linux/package.sh")).unwrap();
    assert!(!linux_pkg.contains("curl ") && !linux_pkg.contains("https://"), "linux package.sh must perform zero external network downloads");
}

#[test]
fn r2_s13_08_09_10_11_xtask_cli_gates_and_ci_falsiness() {
    let no_linter_path = ("PATH", Some("/nonexistent-empty-bin"));
    for ci in [None, Some("false"), Some("0")] {
        let out = run_xtask(&["workflows"], &[("CI", ci), no_linter_path]).unwrap();
        assert!(!out.status.success(), "expected `xtask workflows` without linters to fail (CI={ci:?})");
        let err_txt = String::from_utf8_lossy(&out.stderr);
        assert!(err_txt.contains("neither `actionlint` nor `shellcheck` is installed"), "CI={ci:?} must take the non-CI path: {err_txt}");
        assert!(!err_txt.contains("is not installed in PATH (required when CI=true)"), "CI={ci:?} must not be treated as CI: {err_txt}");
    }
    let in_ci = run_xtask(&["workflows"], &[("CI", Some("true")), no_linter_path]).unwrap();
    assert!(!in_ci.status.success(), "expected `xtask workflows` without linters to fail when CI=true");
    let err_txt = String::from_utf8_lossy(&in_ci.stderr);
    assert!(err_txt.contains("`actionlint` is not installed in PATH (required when CI=true)"), "{err_txt}");

    let root = workspace_root().unwrap();
    let control_proto = fs::read_to_string(root.join("docs/control-protocol.md")).unwrap();
    let agents = fs::read_to_string(root.join("AGENTS.md")).unwrap();
    assert!(control_proto.contains("--window"), "R2-S11-09 missing --window in control-protocol.md");
    assert!(control_proto.contains("all synced `UI_COMMANDS`"));
    assert!(!control_proto.contains("`32` synced `UI_COMMANDS`"));
    assert!(
        agents.contains("`cmd::registry()`")
            && agents.contains("cargo xtask commands")
            && !agents.contains("once R0 generators land")
            && agents.contains("cargo xtask workflows")
    );
    assert!(fs::read_to_string(root.join("xtask/src/main.rs")).unwrap().contains("xtask::run_cli()"));
    assert!(fs::read_to_string(root.join("xtask/src/lib.rs")).unwrap().contains("ci::run(&root, rest)"));

    let mut sources = Vec::new();
    collect_rs_files(&root.join("xtask/src"), &mut sources).unwrap();
    assert!(sources.len() > 1, "expected xtask sources under xtask/src");
    for path in sources.iter().filter(|p| !p.ends_with("workflows.rs")) {
        let text = fs::read_to_string(path).unwrap();
        for raw in ["var_os(\"CI\")", "var(\"CI\")"] {
            assert!(!text.contains(raw), "R2-S13-09: {} reads `{raw}` instead of workflows::is_ci_env()", path.display());
        }
    }
}

#[cfg(unix)]
#[test]
fn r2_s11_10_macos_verify_sh_checks_dmg_app_and_require_notarized_cli() {
    use std::os::unix::fs::PermissionsExt;

    let root = workspace_root().unwrap();
    let verify_sh = root.join("packaging/macos/verify.sh");
    let syntax = Command::new("bash").arg("-n").arg(&verify_sh).output().unwrap();
    assert!(syntax.status.success(), "{}", String::from_utf8_lossy(&syntax.stderr));

    let fx = TempDirGuard::new("verify-sh").unwrap();
    let (bin_dir, dmg_mount) = (fx.path.join("bin"), fx.path.join("mount"));
    fs::create_dir_all(&bin_dir).unwrap();
    fs::create_dir_all(&dmg_mount).unwrap();
    let write_exe = |path: &Path, body: &str| {
        fs::write(path, body).unwrap();
        let mut perms = fs::metadata(path).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(path, perms).unwrap();
    };
    let hdiutil = format!(
        "#!/usr/bin/env bash\ncase \"$1\" in\n  attach) cp -R \"{}/.\" \"$4/\" 2>/dev/null || true ; printf '/dev/disk99\\tApple_HFS\\t%s\\n' \"$4\" ;;\n  detach) exit 0 ;;\nesac\n",
        dmg_mount.display()
    );
    for (name, body) in [
        ("hdiutil", hdiutil.as_str()),
        ("plutil", "#!/usr/bin/env bash\nexit 0\n"),
        (
            "codesign",
            "#!/usr/bin/env bash\nif [ \"$1\" = \"-dv\" ]; then\n  if [ \"${MOCK_SIGNED:-0}\" = \"1\" ]; then\n    echo 'Authority=Developer ID Application: Test' >&2\n    echo 'flags=0x10000(runtime)' >&2\n    echo 'Timestamp=Jan 1, 2026' >&2\n  else\n    echo 'Signature=adhoc' >&2\n  fi\n  exit 0\nfi\nif [ \"$1\" = \"--test-requirement==notarized\" ]; then\n  if [ \"${MOCK_CLI_NOTARIZED:-${MOCK_NOTARIZED:-0}}\" = \"1\" ]; then exit 0; fi\n  echo 'rejected (un-notarized executable)' >&2\n  exit 1\nfi\nexit 0\n",
        ),
        ("xcrun", "#!/usr/bin/env bash\nif [ \"${MOCK_NOTARIZED:-0}\" = \"1\" ]; then exit 0; fi\nexit 1\n"),
        (
            "spctl",
            "#!/usr/bin/env bash\nlast_arg=\"${!#}\"\ncase \"$last_arg\" in\n  *.app|*.dmg)\n    if [ \"${MOCK_NOTARIZED:-0}\" = \"1\" ]; then exit 0; fi\n    ;;\n  *)\n    echo 'rejected (the code is valid but does not seem to be an app)' >&2\n    exit 3\n    ;;\nesac\necho 'rejected (not notarized)' >&2\nexit 3\n",
        ),
        ("lipo", "#!/usr/bin/env bash\necho 'x86_64 arm64'\n"),
        ("arch", "#!/usr/bin/env bash\nshift\nexec \"$@\"\n"),
        ("uname", "#!/usr/bin/env bash\ncase \"${1:-}\" in\n  -m) echo 'arm64' ;;\n  *) echo \"${MOCK_UNAME_S:-Darwin}\" ;;\nesac\n"),
    ] {
        write_exe(&bin_dir.join(name), body);
    }

    let dmg = fx.path.join("app.dmg");
    fs::write(&dmg, b"dmg").unwrap();
    let path_env = format!("{}:/usr/bin:/bin", bin_dir.display());
    let run_verify = |extra_args: &[&str], envs: &[(&str, &str)]| {
        let mut cmd = Command::new("bash");
        cmd.arg(&verify_sh)
            .args(["--arch", "universal"])
            .args(extra_args)
            .arg(dmg.to_str().unwrap())
            .env("PATH", &path_env)
            .env("CURVEBOOK_VERIFY_RETRY_DELAY_SECS", "0");
        for &(k, v) in envs {
            cmd.env(k, v);
        }
        let out = cmd.output().unwrap();
        (out.status.success(), String::from_utf8_lossy(&out.stderr).into_owned())
    };

    let (ok, err) = run_verify(&[], &[("MOCK_UNAME_S", "Linux")]);
    assert!(!ok && err.contains("must run on macOS"), "{err}");
    let (ok, err) = run_verify(&[], &[]);
    assert!(!ok && err.contains("CurveBook.app"), "{err}");

    fs::create_dir_all(dmg_mount.join("CurveBook.app/Contents/MacOS")).unwrap();
    fs::write(dmg_mount.join("CurveBook.app/Contents/Info.plist"), "<plist/>").unwrap();
    write_exe(&dmg_mount.join("CurveBook.app/Contents/MacOS/curvebook"), "#!/usr/bin/env bash\nexit 0\n");
    let (ok, err) = run_verify(&[], &[]);
    assert!(!ok && err.contains("curvebook-cli"), "{err}");

    write_exe(&dmg_mount.join("CurveBook.app/Contents/MacOS/curvebook-cli"), "#!/usr/bin/env bash\necho 'curvebook-cli 0.1.0'\n");
    assert!(!run_verify(&["--require-notarized"], &[("MOCK_SIGNED", "0")]).0);
    let (ok, err) = run_verify(&["--require-notarized"], &[("MOCK_SIGNED", "1"), ("MOCK_NOTARIZED", "1"), ("MOCK_CLI_NOTARIZED", "0")]);
    assert!(!ok && err.contains("un-notarized"), "expected notarization check failure for bundled curvebook-cli, got stderr={err}");
    let (ok, err) = run_verify(&["--require-notarized"], &[("MOCK_SIGNED", "1"), ("MOCK_NOTARIZED", "1"), ("MOCK_CLI_NOTARIZED", "1")]);
    assert!(ok, "stderr={err}");
}

fn ps_call_operator_targets(line: &str) -> Vec<&str> {
    let mut targets = Vec::new();
    let mut rest = line;
    while let Some((_, after_amp)) = rest.split_once('&') {
        let trimmed = after_amp.trim_start();
        if let Some(after_open) = trimmed.strip_prefix('(') {
            let mut depth = 1usize;
            let mut end = after_open.len();
            for (i, ch) in after_open.char_indices() {
                match ch {
                    '(' => depth += 1,
                    ')' => {
                        depth = depth.saturating_sub(1);
                        if depth == 0 {
                            end = i;
                            break;
                        }
                    }
                    _ => {}
                }
            }
            targets.push(after_open.get(..end).unwrap_or(after_open));
            rest = after_open.get(end..).unwrap_or("");
        } else {
            let tok = trimmed.split_whitespace().next().unwrap_or("");
            targets.push(tok);
            rest = trimmed.get(tok.len()..).unwrap_or("");
        }
    }
    targets
}

fn has_bare_gui_exe_call(line: &str) -> bool {
    ps_call_operator_targets(line).into_iter().any(|target| target.contains("curvebook.exe") || target.contains("$guiExe"))
}

#[test]
fn windows_gui_smoke_invocations_capture_exit_code_and_streams() -> Result<(), String> {
    // Verify the scanner catches every bare GUI invocation form while allowing sign.ps1 and CLI calls.
    assert!(has_bare_gui_exe_call("  & $guiExe --version"));
    assert!(has_bare_gui_exe_call("Invoke-Native 'x' { & (Join-Path $Stage 'curvebook.exe') --headless-once }"));
    assert!(has_bare_gui_exe_call("  & ./target/x86_64-pc-windows-msvc/release/curvebook.exe --headless-once"));
    assert!(!has_bare_gui_exe_call("& (Join-Path $PSScriptRoot 'sign.ps1') @signFlags (Join-Path $Stage 'curvebook.exe')"));
    assert!(!has_bare_gui_exe_call("& (Join-Path $Stage 'curvebook-cli.exe') --version"));

    let root = workspace_root()?;
    let helper_rel = "packaging/windows/invoke-gui-exe.ps1";
    let helper_text = fs::read_to_string(root.join(helper_rel)).map_err(|e| format!("read {helper_rel}: {e}"))?;
    assert!(helper_text.contains("function Invoke-GuiExe"), "{helper_rel} must define Invoke-GuiExe helper");
    for required in [
        "Start-Process",
        "-Wait",
        "-PassThru",
        "-NoNewWindow",
        "-RedirectStandardOutput",
        "-RedirectStandardError",
        "$outFile",
        "$errFile",
        "$proc.ExitCode -ne 0",
        "Remove-Item",
        "finally",
    ] {
        assert!(helper_text.contains(required), "{helper_rel} missing `{required}` for GUI exit-code/stream capture");
    }
    for rel in ["packaging/windows/smoke-test.ps1", "packaging/windows/package.ps1", ".github/workflows/windows-store.yml"] {
        let text = fs::read_to_string(root.join(rel)).map_err(|e| format!("read {rel}: {e}"))?;
        for (idx, line) in text.lines().enumerate() {
            let trimmed = line.trim();
            if trimmed.starts_with('#') {
                continue;
            }
            assert!(
                !has_bare_gui_exe_call(trimmed),
                "{rel}:{}: bare `&` invocation of GUI-subsystem curvebook.exe drops exit code: {trimmed}",
                idx + 1
            );
        }
        for required in ["invoke-gui-exe.ps1", "Invoke-GuiExe", "CURVEBOOK_NO_PREFS", "^CurveBook\\s+\\S+"] {
            assert!(text.contains(required), "{rel} missing `{required}` for GUI exit-code/stream capture");
        }
    }
    Ok(())
}

#[cfg(unix)]
fn extract_workflow_step_run(yaml: &str, step_name: &str) -> Result<String, String> {
    let needle = format!("- name: {step_name}");
    let mut lines = yaml.lines().peekable();
    let mut found_step = false;
    let mut run_indent = None::<usize>;
    let mut block = Vec::new();
    while let Some(line) = lines.next() {
        if !found_step {
            if line.trim() == needle {
                found_step = true;
            }
            continue;
        }
        if let Some(min_indent) = run_indent {
            if line.trim().is_empty() {
                block.push(String::new());
                continue;
            }
            let indent = line.bytes().take_while(|&b| b == b' ').count();
            if indent < min_indent {
                break;
            }
            block.push(line.get(min_indent..).unwrap_or("").to_owned());
        } else if line.trim() == "run: |" {
            let key_indent = line.bytes().take_while(|&b| b == b' ').count();
            let first_indent = lines
                .peek()
                .map(|next| next.bytes().take_while(|&b| b == b' ').count())
                .filter(|&n| n > key_indent)
                .ok_or_else(|| format!("empty `run: |` block for step `{step_name}`"))?;
            run_indent = Some(first_indent);
        }
    }
    if block.is_empty() {
        return Err(format!("step `{step_name}` `run: |` block not found"));
    }
    Ok(format!("{}\n", block.join("\n")))
}

#[cfg(unix)]
#[test]
fn release_publish_draft_gate_fails_closed_on_api_errors_and_handles_paginated_drafts() -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;

    let root = workspace_root()?;
    let release_yml = fs::read_to_string(root.join(".github/workflows/release.yml")).map_err(|e| format!("read release.yml: {e}"))?;
    assert!(
        release_yml.contains("./packaging/check-draft-binding.sh >/dev/null"),
        "release.yml pre-attest gate must invoke ./packaging/check-draft-binding.sh"
    );
    let create_or_update_script = extract_workflow_step_run(&release_yml, "Create or update draft GitHub Release")?;
    assert!(
        create_or_update_script.contains("./packaging/check-draft-binding.sh"),
        "Create or update draft GitHub Release step must invoke ./packaging/check-draft-binding.sh"
    );

    let fx = TempDirGuard::new("release-draft-gate")?;
    let update_script_path = fx.path.join("create-or-update.sh");
    fs::write(&update_script_path, &create_or_update_script).map_err(|e| e.to_string())?;

    let origin_dir = fx.path.join("origin.git");
    let repo_dir = fx.path.join("repo");
    let bin_dir = fx.path.join("bin");
    fs::create_dir_all(&origin_dir).map_err(|e| e.to_string())?;
    fs::create_dir_all(repo_dir.join("packaging")).map_err(|e| e.to_string())?;
    fs::create_dir_all(&bin_dir).map_err(|e| e.to_string())?;

    let script_path = repo_dir.join("packaging/check-draft-binding.sh");
    let verify_dst = repo_dir.join("packaging/verify-draft-binding.sh");
    for (src, dst) in [("packaging/check-draft-binding.sh", &script_path), ("packaging/verify-draft-binding.sh", &verify_dst)] {
        fs::copy(root.join(src), dst).map_err(|e| e.to_string())?;
        let mut perms = fs::metadata(dst).map_err(|e| e.to_string())?.permissions();
        perms.set_mode(0o755);
        fs::set_permissions(dst, perms).map_err(|e| e.to_string())?;
    }
    for path in [&script_path, &verify_dst, &update_script_path] {
        let syntax = Command::new("bash").arg("-n").arg(path).output().map_err(|e| e.to_string())?;
        assert!(syntax.status.success(), "bash -n {} failed: {}", path.display(), String::from_utf8_lossy(&syntax.stderr));
    }

    let run_git = |cwd: &Path, args: &[&str]| -> Result<String, String> {
        let out = Command::new("git")
            .current_dir(cwd)
            .args(args)
            .env("GIT_AUTHOR_NAME", "CurveBook Test")
            .env("GIT_AUTHOR_EMAIL", "test@curvebook.invalid")
            .env("GIT_COMMITTER_NAME", "CurveBook Test")
            .env("GIT_COMMITTER_EMAIL", "test@curvebook.invalid")
            .output()
            .map_err(|e| e.to_string())?;
        if !out.status.success() {
            return Err(format!("git {:?} failed: {}", args, String::from_utf8_lossy(&out.stderr)));
        }
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
    };

    run_git(&origin_dir, &["init", "--bare"])?;
    run_git(&repo_dir, &["init", "-b", "main"])?;
    fs::write(repo_dir.join("README.md"), "a\n").map_err(|e| e.to_string())?;
    run_git(&repo_dir, &["add", "README.md"])?;
    run_git(&repo_dir, &["commit", "-m", "commit a"])?;
    let sha_a = run_git(&repo_dir, &["rev-parse", "HEAD"])?;
    fs::write(repo_dir.join("README.md"), "b\n").map_err(|e| e.to_string())?;
    run_git(&repo_dir, &["add", "README.md"])?;
    run_git(&repo_dir, &["commit", "-m", "commit b"])?;
    let sha_b = run_git(&repo_dir, &["rev-parse", "HEAD"])?;
    run_git(&repo_dir, &["remote", "add", "origin", origin_dir.to_str().ok_or("non-utf8 origin")?])?;

    let mock_gh = bin_dir.join("gh");
    fs::write(
        &mock_gh,
        "#!/usr/bin/env bash\nset -euo pipefail\nif [ \"$*\" != \"api --paginate repos/curvebook/curvebook/releases\" ]; then\n  echo \"unexpected gh invocation: $*\" >&2\n  exit 99\nfi\nif [ -n \"${MOCK_GH_STDERR:-}\" ]; then printf '%s\\n' \"$MOCK_GH_STDERR\" >&2; fi\nprintf '%s' \"${MOCK_GH_STDOUT:-}\"\nexit \"${MOCK_GH_EXIT:-0}\"\n",
    )
    .map_err(|e| e.to_string())?;
    let mut gperms = fs::metadata(&mock_gh).map_err(|e| e.to_string())?.permissions();
    gperms.set_mode(0o755);
    fs::set_permissions(&mock_gh, gperms).map_err(|e| e.to_string())?;

    let path_env = format!("{}:{}", bin_dir.display(), std::env::var("PATH").unwrap_or_default());
    let run_gate = |expected_sha: &str, mock_stdout: &str, mock_stderr: &str, mock_exit: &str| -> Result<(bool, String), String> {
        let out = Command::new("bash")
            .arg(&script_path)
            .current_dir(&repo_dir)
            .env("PATH", &path_env)
            .env("GH_TOKEN", "test-token")
            .env("GITHUB_REPOSITORY", "curvebook/curvebook")
            .env("RELEASE_TAG", "v0.1.0-beta.4")
            .env("EXPECTED_SHA", expected_sha)
            .env("MOCK_GH_STDOUT", mock_stdout)
            .env("MOCK_GH_STDERR", mock_stderr)
            .env("MOCK_GH_EXIT", mock_exit)
            .output()
            .map_err(|e| e.to_string())?;
        Ok((out.status.success(), String::from_utf8_lossy(&out.stderr).into_owned()))
    };

    // 1. Fresh repo with no releases passes.
    let (ok, err) = run_gate(&sha_a, "[]", "", "0")?;
    assert!(ok, "fresh empty releases list must pass, stderr={err}");

    // 2. Transient HTTP 500 / 429 / network failure fails closed (never treated as draft_exists=false).
    let (ok, err) = run_gate(&sha_a, "", "gh: HTTP 502 Bad Gateway", "1")?;
    assert!(!ok, "HTTP 502 from gh api must fail closed");
    assert!(err.contains("HTTP 502"), "expected gh error on stderr, got: {err}");

    // 3. Empty or non-array API payload fails closed even if gh exited 0.
    for bad_payload in ["", "{}", "{\"message\":\"rate limit exceeded\"}"] {
        let (ok, err) = run_gate(&sha_a, bad_payload, "", "0")?;
        assert!(!ok, "malformed API payload `{bad_payload}` must fail closed (stderr={err})");
    }

    // 4. Multi-page paginated response with matching draft on page 2 and matching SHA passes.
    let multi_page_draft = format!(
        "[{{\"tag_name\":\"v0.1.0-beta.3\",\"draft\":false,\"target_commitish\":\"{sha_b}\"}}]\n[{{\"tag_name\":\"v0.1.0-beta.4\",\"draft\":true,\"target_commitish\":\"{sha_a}\"}}]\n"
    );
    let (ok, err) = run_gate(&sha_a, &multi_page_draft, "", "0")?;
    assert!(ok, "paginated draft matching EXPECTED_SHA must pass, stderr={err}");

    // 5. Same paginated draft fails closed when rerun from a different commit.
    let (ok, err) = run_gate(&sha_b, &multi_page_draft, "", "0")?;
    assert!(!ok, "mismatched-commit draft must fail closed");
    assert!(err.contains("targetCommitish"), "expected targetCommitish mismatch error, got: {err}");

    // 6. Published release (draft: false) fails closed even when commit matches.
    let published = format!("[{{\"tag_name\":\"v0.1.0-beta.4\",\"draft\":false,\"target_commitish\":\"{sha_a}\"}}]");
    let (ok, err) = run_gate(&sha_a, &published, "", "0")?;
    assert!(!ok, "published release must fail closed");
    assert!(err.contains("refusing to overwrite already-published release"), "got: {err}");

    // 7. Duplicate matching releases (>1 for the same tag) fail closed.
    let duplicate = format!(
        "[{{\"tag_name\":\"v0.1.0-beta.4\",\"draft\":true,\"target_commitish\":\"{sha_a}\"}},{{\"tag_name\":\"v0.1.0-beta.4\",\"draft\":true,\"target_commitish\":\"{sha_a}\"}}]"
    );
    let (ok, err) = run_gate(&sha_a, &duplicate, "", "0")?;
    assert!(!ok, "duplicate matching releases must fail closed");
    assert!(err.contains("expected at most 1 GitHub Release"), "got: {err}");

    Ok(())
}

#[test]
fn cb_1946_1949_1950_1951_ci_mutants_flatpak_and_worktree_cleanup_contracts() -> Result<(), String> {
    let root = workspace_root()?;

    // CB-1946: CI must never cancel runs on `main` pushes.
    let ci_yml = fs::read_to_string(root.join(".github/workflows/ci.yml")).map_err(|e| e.to_string())?;
    assert!(
        ci_yml.contains("cancel-in-progress: ${{ github.event_name == 'pull_request' }}"),
        "ci.yml must only cancel in-progress runs on pull_request events"
    );
    assert!(
        ci_yml.contains("group: ci-${{ github.event_name == 'pull_request' && github.ref || github.run_id }}"),
        "ci.yml must give each main push its own concurrency group"
    );

    // CB-1949: Weekly mutation test must accept timeout exit code 3 and upload report with `if: always()`.
    let mutants_yml = fs::read_to_string(root.join(".github/workflows/mutants.yml")).map_err(|e| e.to_string())?;
    assert!(mutants_yml.contains("[ \"$status\" -ne 3 ]"), "mutants.yml must accept timeout exit code 3");
    assert!(mutants_yml.contains("if: always() && steps.diff.outputs.has_diff == 'true'"), "mutants.yml must upload report with if: always()");

    // CB-1950: Flatpak manifest and workflow must generate, install, check, and stage THIRD-PARTY-LICENSES.html.
    let flatpak_yml = fs::read_to_string(root.join(".github/workflows/flatpak.yml")).map_err(|e| e.to_string())?;
    let flatpak_manifest = fs::read_to_string(root.join("packaging/linux/flatpak/org.curvebook.CurveBook.yml")).map_err(|e| e.to_string())?;
    assert!(flatpak_yml.contains("cargo about generate --locked about.hbs -o licenses/THIRD-PARTY-LICENSES.html"));
    assert!(flatpak_yml.contains("/app/share/licenses/org.curvebook.CurveBook/THIRD-PARTY-LICENSES.html"));
    assert!(flatpak_yml.contains("THIRD-PARTY-LICENSES.html"));
    assert!(
        flatpak_manifest
            .contains("install -Dm644 licenses/THIRD-PARTY-LICENSES.html /app/share/licenses/org.curvebook.CurveBook/THIRD-PARTY-LICENSES.html")
    );
    assert!(flatpak_manifest.contains("install -Dm644 licenses/THIRD-PARTY-LICENSES.html /app/share/doc/curvebook/THIRD-PARTY-LICENSES.html"));

    // CB-1998: Oracle workflow must run test_oracle_drift.py unit tests before check_oracle_drift.py.
    let oracles_yml = fs::read_to_string(root.join(".github/workflows/oracles.yml")).map_err(|e| e.to_string())?;
    let test_idx = oracles_yml
        .find("python3 -m unittest discover -s crates/testkit/reference -p \"test_*.py\" -v")
        .ok_or("oracles.yml missing test_oracle_drift.py unittest step")?;
    let check_idx = oracles_yml.find("python3 crates/testkit/reference/check_oracle_drift.py").ok_or("oracles.yml missing check_oracle_drift.py")?;
    assert!(test_idx < check_idx, "oracles.yml must run oracle drift unit tests before check_oracle_drift.py");

    // CB-1951: clean-worktrees.sh must pass bash -n and protect newly created worktrees without commits.
    #[cfg(unix)]
    {
        let script = root.join("scripts/clean-worktrees.sh");
        let syntax = Command::new("bash").arg("-n").arg(&script).output().map_err(|e| e.to_string())?;
        assert!(syntax.status.success(), "bash -n clean-worktrees.sh failed: {}", String::from_utf8_lossy(&syntax.stderr));

        let fx = TempDirGuard::new("clean-worktrees-cb1951")?;
        let repo = fx.path.join("repo");
        fs::create_dir_all(&repo).map_err(|e| e.to_string())?;
        let run_git = |cwd: &Path, args: &[&str]| -> Result<String, String> {
            let out = Command::new("git")
                .current_dir(cwd)
                .args(args)
                .env("GIT_AUTHOR_NAME", "CurveBook Test")
                .env("GIT_AUTHOR_EMAIL", "test@curvebook.invalid")
                .env("GIT_COMMITTER_NAME", "CurveBook Test")
                .env("GIT_COMMITTER_EMAIL", "test@curvebook.invalid")
                .output()
                .map_err(|e| e.to_string())?;
            if !out.status.success() {
                return Err(format!("git {:?} failed: {}", args, String::from_utf8_lossy(&out.stderr)));
            }
            Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
        };

        run_git(&repo, &["init", "-b", "main"])?;
        fs::write(repo.join("f.txt"), "base\n").map_err(|e| e.to_string())?;
        run_git(&repo, &["add", "f.txt"])?;
        run_git(&repo, &["commit", "-m", "base"])?;

        // 1. Fresh worktree created before main moves ahead (zero commits of its own).
        let wt_before = repo.join(".cb-worktrees/wt-before-main-advances");
        run_git(&repo, &["worktree", "add", "-b", "feat/before", wt_before.to_str().ok_or("utf8")?, "main"])?;

        // 2. Real feature branch with its own commit, then merged into main.
        let wt_merged = repo.join(".cb-worktrees/wt-merged");
        run_git(&repo, &["worktree", "add", "-b", "feat/merged", wt_merged.to_str().ok_or("utf8")?, "main"])?;
        fs::write(wt_merged.join("feature.txt"), "done\n").map_err(|e| e.to_string())?;
        run_git(&wt_merged, &["add", "feature.txt"])?;
        run_git(&wt_merged, &["commit", "-m", "feat work"])?;
        run_git(&repo, &["merge", "--no-ff", "feat/merged", "-m", "merge feat/merged"])?;

        // 3. Brand-new worktree right at current main HEAD.
        let wt_fresh = repo.join(".cb-worktrees/wt-fresh");
        run_git(&repo, &["worktree", "add", "-b", "feat/fresh", wt_fresh.to_str().ok_or("utf8")?, "main"])?;

        // Default minimum age keeps even the merged worktree while it is brand new.
        let out_recent = Command::new("bash").arg(&script).arg("--apply").current_dir(&repo).output().map_err(|e| e.to_string())?;
        assert!(out_recent.status.success(), "{}", String::from_utf8_lossy(&out_recent.stderr));
        assert!(wt_fresh.is_dir(), "fresh worktree at main must be kept");
        assert!(wt_before.is_dir(), "fresh worktree created before main advanced must be kept");
        assert!(wt_merged.is_dir(), "recent merged worktree must be kept under default min age");

        // With MIN_AGE_SECS=0, merged worktree is removed while BOTH zero-commit fresh worktrees stay intact.
        let out_age0 = Command::new("bash")
            .arg(&script)
            .arg("--apply")
            .current_dir(&repo)
            .env("CURVEBOOK_WORKTREE_MIN_AGE_SECS", "0")
            .output()
            .map_err(|e| e.to_string())?;
        assert!(out_age0.status.success(), "{}", String::from_utf8_lossy(&out_age0.stderr));
        let stdout = String::from_utf8_lossy(&out_age0.stdout);
        assert!(wt_fresh.is_dir(), "zero-commit fresh worktree at main must survive cleanup: {stdout}");
        assert!(wt_before.is_dir(), "zero-commit worktree before main advance must survive cleanup: {stdout}");
        assert!(!wt_merged.exists(), "genuinely merged worktree should be removed once past min age: {stdout}");
    }

    Ok(())
}
