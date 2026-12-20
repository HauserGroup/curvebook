//! Release channel classification, release-artifact container scanning, and beta-asset checks.

use super::common::{TempDirGuard, build_ustar_bytes, gzip_stored, run_release_scan, workspace_root, write_sha256sums_for_dir};
use super::zip_helper::ZipWriter;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[cfg(unix)]
fn classify(args: &[&str]) -> Result<std::process::Output, String> {
    std::process::Command::new("bash")
        .arg(workspace_root()?.join("packaging/release-channel.sh"))
        .args(args)
        .output()
        .map_err(|e| format!("run packaging/release-channel.sh: {e}"))
}

#[cfg(unix)]
#[test]
fn r014_release_channel_marks_semver_prereleases() {
    // (version, alpha input, expected prerelease, expected title)
    let cases: &[(&str, &str, &str, &str)] = &[
        ("0.1.0-alpha.1", "true", "true", "CurveBook Alpha v0.1.0-alpha.1"),
        ("0.1.0-alpha.2", "", "true", "CurveBook Alpha v0.1.0-alpha.2"),
        ("v0.1.0-rc.1", "", "true", "CurveBook Release Candidate v0.1.0-rc.1"),
        ("0.1.0-rc1", "", "true", "CurveBook Release Candidate v0.1.0-rc1"),
        ("0.2.0-BETA.2", "", "true", "CurveBook Beta v0.2.0-BETA.2"),
        ("1.0.0-dev.3+sha.abc", "", "true", "CurveBook Prerelease v1.0.0-dev.3+sha.abc"),
        ("1.0.0", "true", "true", "CurveBook Alpha v1.0.0"),
        ("1.0.0", "", "false", "CurveBook v1.0.0"),
        ("1.0.0", "false", "false", "CurveBook v1.0.0"),
        // A hyphen inside build metadata is not a pre-release marker.
        ("1.0.0+build-5", "", "false", "CurveBook v1.0.0+build-5"),
    ];
    for &(ver, alpha, prerelease, title) in cases {
        let out = classify(&[ver, alpha]).unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success(), "{ver}: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(stdout, format!("prerelease={prerelease}\ntitle={title}\n"), "{ver} (alpha={alpha:?})");
    }
}

#[cfg(unix)]
#[test]
fn r014_release_channel_rejects_invalid_versions() {
    for bad in ["", "0.1", "1.0.0-", "1.0.0+", "v", "1.0.0 rc", "1.0.0-rc.1\n"] {
        let out = classify(&[bad]).unwrap();
        assert!(!out.status.success(), "{bad:?} must be rejected");
        assert!(out.stdout.is_empty(), "{bad:?} must not emit outputs: {}", String::from_utf8_lossy(&out.stdout));
    }
}

#[test]
fn r014_release_workflow_uses_release_channel_for_prerelease_flag() {
    let release = fs::read_to_string(workspace_root().unwrap().join(".github/workflows/release.yml")).expect("read release.yml");
    assert!(
        release.contains("./packaging/release-channel.sh \"$ver\" \"${ALPHA_RELEASE:-}\" >> \"$GITHUB_OUTPUT\""),
        "the publish job must classify the resolved version with packaging/release-channel.sh"
    );
    assert!(release.contains("RELEASE_PRERELEASE: ${{ steps.release_meta.outputs.prerelease }}"));
    assert!(release.contains("RELEASE_TITLE: ${{ steps.release_meta.outputs.title }}"));
    assert!(release.contains("release_flags+=(--latest=false)"), "prereleases must never become the Latest release");
    assert!(release.contains("release channel did not classify"), "an unclassified version must fail closed");
    assert!(!release.contains("prerelease=false\n"), "the prerelease flag must not be hardcoded in the workflow");
}

fn join(parts: &[&str]) -> String {
    parts.concat()
}
fn read_repo(root: &Path, rel: &str) -> Result<Vec<u8>, String> {
    fs::read(root.join(rel)).map_err(|e| format!("read {rel}: {e}"))
}

#[cfg(target_os = "macos")]
fn try_create_macos_dmg(src_folder: &Path, dmg_out: &Path) -> bool {
    Command::new("/usr/bin/hdiutil")
        .args([
            "create",
            "-srcfolder",
            &src_folder.to_string_lossy(),
            "-volname",
            "CurveBook",
            "-fs",
            "HFS+",
            "-format",
            "UDRO",
            "-nospotlight",
            "-ov",
            &dmg_out.to_string_lossy(),
        ])
        .output()
        .is_ok_and(|o| o.status.success() && dmg_out.is_file())
}

fn assert_scan_fails_with(dir: &Path, needles: &[&str]) -> Result<(), String> {
    let out = run_release_scan(&[dir.to_str().ok_or("non-utf8 path")?])?;
    assert!(!out.status.success(), "expected release-scan to fail on {}", dir.display());
    let stderr = String::from_utf8_lossy(&out.stderr);
    for &needle in needles {
        assert!(stderr.contains(needle), "expected `{needle}` in stderr:\n{stderr}");
    }
    Ok(())
}

fn seed_single_and_fail(fx: &TempDirGuard, sub: &str, fname: &str, bytes: &[u8], needles: &[&str]) -> Result<(), String> {
    let dir = fx.path.join(sub);
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    fs::write(dir.join(fname), bytes).map_err(|e| e.to_string())?;
    write_sha256sums_for_dir(&dir)?;
    assert_scan_fails_with(&dir, needles)
}

#[test]
fn r026_clean_release_directory_passes_sha256_and_all_container_scanners() -> Result<(), String> {
    let (root, fx) = (workspace_root()?, TempDirGuard::new("clean")?);
    let rel_dir = fx.path.join("release");
    fs::create_dir_all(&rel_dir).unwrap();

    let icon_32 = read_repo(&root, "assets/app-icon/hicolor/32x32/apps/org.curvebook.CurveBook.png")?;
    let icon_svg = read_repo(&root, "assets/ui/icons/curve_fit.svg")?;
    let mime_xml = read_repo(&root, "packaging/linux/org.curvebook.CurveBook.mime.xml")?;
    let desktop_entry = read_repo(&root, "packaging/linux/org.curvebook.CurveBook.desktop")?;
    let assets_md = read_repo(&root, "ASSETS.md")?;
    let notice = read_repo(&root, "NOTICE")?;

    fs::write(
        rel_dir.join("THIRD-PARTY-LICENSES.html"),
        "<!doctype html><html><head><title>CurveBook Third-Party Licenses</title></head><body><p>MIT OR Apache-2.0</p></body></html>\n",
    )
    .unwrap();
    fs::write(
        rel_dir.join("curvebook-0.1.0.cdx.json"),
        serde_json::to_vec_pretty(&serde_json::json!({
            "bomFormat": "CycloneDX", "specVersion": "1.5", "serialNumber": "urn:uuid:01234567-89ab-5cde-8f01-23456789abcd", "version": 1,
            "metadata": {"component": {"type": "application", "name": "curvebook", "version": "0.1.0"}},
            "components": [{"type": "application", "name": "curvebook-cli", "version": "0.1.0"}, {"type": "library", "name": "serde", "version": "1.0.219", "purl": "pkg:cargo/serde@1.0.219"}]
        })).unwrap(),
    ).unwrap();

    let mut cli_zip = ZipWriter::new();
    for (p, b) in [
        ("curvebook-cli-0.1.0/index.html", b"<!doctype html><title>CurveBook</title><input accept=\".curvebook,.pzfx,.prism\">".as_slice()),
        ("curvebook-cli-0.1.0/icons/32/org.curvebook.CurveBook.png", &icon_32),
        ("curvebook-cli-0.1.0/icons/table.svg", &icon_svg),
        ("curvebook-cli-0.1.0/ASSETS.md", &assets_md),
        ("curvebook-cli-0.1.0/NOTICE", &notice),
    ] {
        cli_zip.add_file(p, b.to_vec()).unwrap();
    }
    fs::write(rel_dir.join("curvebook-cli-0.1.0.zip"), cli_zip.finish().unwrap()).unwrap();

    let tgz_bytes = gzip_stored(&build_ustar_bytes(&[
        ("curvebook-0.1.0-freebsd-x86_64/usr/bin/curvebook", b"\x7fELF_clean_binary_stub"),
        ("curvebook-0.1.0-freebsd-x86_64/usr/share/applications/org.curvebook.CurveBook.desktop", &desktop_entry),
        ("curvebook-0.1.0-freebsd-x86_64/usr/share/mime/packages/org.curvebook.CurveBook.xml", &mime_xml),
        ("curvebook-0.1.0-freebsd-x86_64/usr/share/icons/hicolor/32x32/apps/org.curvebook.CurveBook.png", &icon_32),
        ("curvebook-0.1.0-freebsd-x86_64/usr/share/doc/curvebook/ASSETS.md", &assets_md),
        ("curvebook-0.1.0-freebsd-x86_64/usr/share/doc/curvebook/NOTICE", &notice),
    ])?);
    fs::write(rel_dir.join("curvebook-0.1.0-freebsd-x86_64.tar.gz"), tgz_bytes).unwrap();

    #[cfg(target_os = "macos")]
    let expected_assets = {
        let mut count = 5usize;
        let dmg_src = fx.path.join("dmg-src");
        fs::create_dir_all(dmg_src.join("CurveBook.app/Contents/Resources")).unwrap();
        let plist = fs::read_to_string(root.join("packaging/macos/Info.plist.in"))
            .unwrap()
            .replace("@VERSION@", "0.1.0")
            .replace("@SHORT_VERSION@", "0.1.0")
            .replace("@BUILD_SHA@", "abc1234");
        fs::write(dmg_src.join("CurveBook.app/Contents/Info.plist"), plist).unwrap();
        fs::write(dmg_src.join("CurveBook.app/Contents/Resources/curvebook.icns"), read_repo(&root, "assets/app-icon/curvebook.icns")?).unwrap();
        std::os::unix::fs::symlink("/Applications", dmg_src.join("Applications")).unwrap();
        if try_create_macos_dmg(&dmg_src, &rel_dir.join("curvebook-0.1.0-macos-universal.dmg")) {
            count += 1;
        }
        count
    };
    #[cfg(not(target_os = "macos"))]
    let expected_assets = 5usize;

    write_sha256sums_for_dir(&rel_dir)?;
    let report_path = fx.path.join("scan-report.json");
    let out = run_release_scan(&["--report", report_path.to_str().unwrap(), rel_dir.to_str().unwrap()])?;
    assert!(out.status.success(), "clean release-scan failed:\n{}", String::from_utf8_lossy(&out.stderr));

    let report: serde_json::Value = serde_json::from_str(&fs::read_to_string(&report_path).unwrap()).unwrap();
    assert_eq!(
        (&report["ok"], &report["checksum_verified"], &report["asset_count"]),
        (&serde_json::json!(true), &serde_json::json!(true), &serde_json::json!(expected_assets))
    );
    assert!(report["total_unpacked_files"].as_u64().unwrap() >= 10 && report["total_checked_assets"].as_u64().unwrap() >= 3);
    Ok(())
}

#[test]
fn r026_planted_brand_cleanroom_and_asset_violations_fail_closed_naming_container() -> Result<(), String> {
    let fx = TempDirGuard::new("planted")?;
    let dir = fx.path.join("planted-all");
    fs::create_dir_all(&dir).unwrap();
    let (brand_gp, brand_op, vendor_dm) = (join(&["Gr", "aph", "Pad"]), join(&["Ori", "gin", "Pro"]), join(&["Dot", "mat", "ics"]));

    let mut zw = ZipWriter::new();
    zw.add_file("curvebook-cli/README.md", format!("Compatibility wrapper for {brand_gp}\n").into_bytes()).unwrap();
    zw.add_file("curvebook-cli/fonts/Forbidden.ttf", vec![0x00, 0x01, 0x00, 0x00, 0x00]).unwrap();
    fs::write(dir.join("curvebook-cli-0.1.0.zip"), zw.finish().unwrap()).unwrap();

    let notice_leak = format!("<!-- \u{00a9} 2025 {vendor_dm}. All rights reserved. -->\n");
    let tgz = gzip_stored(&build_ustar_bytes(&[
        ("cb/README.md", format!("Replaces {brand_op} desktop\n").as_bytes()),
        ("cb/sample.xml", notice_leak.as_bytes()),
        ("cb/rogue.svg", b"<svg xmlns=\"http://www.w3.org/2000/svg\"><circle cx=\"8\" cy=\"8\" r=\"4\"/></svg>"),
    ])?);
    fs::write(dir.join("curvebook-0.1.0-freebsd-x86_64.tar.gz"), tgz).unwrap();
    fs::write(dir.join("THIRD-PARTY-LICENSES.html"), format!("<html><title>{brand_gp}</title></html>\n")).unwrap();
    fs::write(dir.join("curvebook-0.1.0.cdx.json"), serde_json::to_vec(&serde_json::json!({"bomFormat": "CycloneDX", "specVersion": "1.5", "serialNumber": "urn:uuid:01234567-89ab-5cde-8f01-23456789abcd", "components": [{"name": "helper", "description": format!("Imports {brand_gp} files")}]})).unwrap()).unwrap();

    write_sha256sums_for_dir(&dir)?;
    assert_scan_fails_with(
        &dir,
        &[
            "curvebook-cli-0.1.0.zip!curvebook-cli/README.md",
            "zero-bundled-fonts",
            "curvebook-0.1.0-freebsd-x86_64.tar.gz!",
            "[cleanroom]",
            "unattributed asset",
            "THIRD-PARTY-LICENSES.html",
            "curvebook-0.1.0.cdx.json",
        ],
    )
}

#[test]
fn r026_sha256sums_tampered_missing_extra_and_absent_manifest_fail_closed() -> Result<(), String> {
    let fx = TempDirGuard::new("checksums")?;
    let valid_zip = ZipWriter::single("curvebook-cli/README.txt", b"Clean CurveBook CLI\n")?;
    let mk = |sub: &str, name: &str| {
        let d = fx.path.join(sub);
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join(name), &valid_zip).unwrap();
        d
    };

    let tampered_dir = mk("tampered", "curvebook-cli.zip");
    write_sha256sums_for_dir(&tampered_dir)?;
    let mut tampered = valid_zip.clone();
    tampered[0] ^= 0xff;
    fs::write(tampered_dir.join("curvebook-cli.zip"), tampered).unwrap();
    assert_scan_fails_with(&tampered_dir, &["SHA-256 mismatch"])?;

    let missing_dir = mk("missing-entry", "curvebook-a.zip");
    write_sha256sums_for_dir(&missing_dir)?;
    fs::write(missing_dir.join("curvebook-b.zip"), &valid_zip).unwrap();
    assert_scan_fails_with(&missing_dir, &["curvebook-b.zip", "missing from `SHA256SUMS.txt`"])?;

    let extra_dir = mk("extra-entry", "curvebook-a.zip");
    write_sha256sums_for_dir(&extra_dir)?;
    let mut sums = fs::read_to_string(extra_dir.join("SHA256SUMS.txt")).unwrap();
    sums.push_str(&format!("{}  curvebook-ghost.zip\n", "0".repeat(64)));
    fs::write(extra_dir.join("SHA256SUMS.txt"), sums).unwrap();
    assert_scan_fails_with(&extra_dir, &["curvebook-ghost.zip", "does not exist"])?;

    let absent_dir = mk("absent-sums", "curvebook-a.zip");
    assert_scan_fails_with(&absent_dir, &["SHA256SUMS.txt"])?;
    let opt_out = run_release_scan(&["--no-checksums", absent_dir.to_str().unwrap()])?;
    assert!(opt_out.status.success(), "{}", String::from_utf8_lossy(&opt_out.stderr));
    Ok(())
}

#[test]
fn r026_unknown_retired_empty_traversal_and_unextractable_containers_fail_closed() -> Result<(), String> {
    let fx = TempDirGuard::new("fail-closed")?;
    let empty_dir = fx.path.join("empty");
    fs::create_dir_all(&empty_dir).unwrap();
    assert_scan_fails_with(&empty_dir, &["empty"])?;

    for unknown in [
        "curvebook-mystery.pkg",
        "curvebook-setup.exe",
        "curvebook-archive.rar",
        "curvebook-0.1.0.deb",
        "curvebook-0.1.0.rpm",
        "curvebook-0.1.0.flatpak",
        "curvebook-0.1.0.AppImage.zsync",
    ] {
        seed_single_and_fail(
            &fx,
            &format!("unknown-{unknown}"),
            unknown,
            b"opaque payload",
            &[unknown, "unsupported or unknown release asset format"],
        )?;
    }
    let evil_zip = ZipWriter::single("../escape.txt", b"escaped")?;
    let evil_tgz = gzip_stored(&build_ustar_bytes(&[("../escape.txt", b"escaped")])?);
    for (sub, fname, bytes, needles) in [
        ("zip-slip", "curvebook-slip.zip", evil_zip.as_slice(), &["curvebook-slip.zip"][..]),
        ("tar-slip", "curvebook-slip.tar.gz", evil_tgz.as_slice(), &["curvebook-slip.tar.gz", "../escape.txt"]),
        ("broken-appimage", "curvebook-broken.AppImage", b"\x7fELF_without_squashfs_superblock".as_slice(), &["curvebook-broken.AppImage"]),
    ] {
        seed_single_and_fail(&fx, sub, fname, bytes, needles)?;
    }
    #[cfg(not(windows))]
    seed_single_and_fail(&fx, "non-win-msi", "curvebook-0.1.0-windows-x64.msi", b"msi-placeholder", &["curvebook-0.1.0-windows-x64.msi"])?;
    #[cfg(target_os = "macos")]
    seed_single_and_fail(&fx, "bad-dmg", "curvebook-corrupt.dmg", b"not-a-valid-udif-dmg", &["curvebook-corrupt.dmg"])?;
    Ok(())
}

#[cfg(unix)]
fn write_mock_msiexec(dir: &Path, args_log: &Path) -> Result<PathBuf, String> {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join("mock-msiexec");
    let body = format!(
        "#!/bin/sh\nset -eu\nprintf '%s\\n' \"$1\" \"$2\" \"$3\" \"$4\" > \"{}\"\n[ \"$1\" = \"/a\" ] && [ \"$3\" = \"/qn\" ]\ntarget=\"${{4#TARGETDIR=}}\"\n[ \"$target\" != \"$4\" ]\ncp \"$2\" \"$target/$(basename \"$2\")\"\nmkdir -p \"$target/PFiles/CurveBook\"\ncp \"$2\" \"$target/PFiles/CurveBook/README.txt\"\n",
        args_log.display()
    );
    fs::write(&path, body).map_err(|e| format!("write mock-msiexec: {e}"))?;
    let mut perms = fs::metadata(&path).map_err(|e| e.to_string())?.permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&path, perms).map_err(|e| e.to_string())?;
    Ok(path)
}

#[cfg(windows)]
fn write_mock_msiexec(dir: &Path, args_log: &Path) -> Result<PathBuf, String> {
    let path = dir.join("mock-msiexec.cmd");
    let body = format!(
        "@echo off\r\nsetlocal\r\nset \"MSI=%~2\"\r\nif \"%~4\"==\"TARGETDIR\" (set \"TARGET=%~5\") else (set \"TARGET=%~4\")\r\nif \"%TARGET:~0,10%\"==\"TARGETDIR=\" set \"TARGET=%TARGET:~10%\"\r\n> \"{}\" (echo %~1& echo %MSI%& echo %~3& echo TARGETDIR=%TARGET%)\r\ncopy /Y \"%MSI%\" \"%TARGET%\\%~nx2\" >nul\r\nmkdir \"%TARGET%\\PFiles\\CurveBook\"\r\ncopy /Y \"%MSI%\" \"%TARGET%\\PFiles\\CurveBook\\README.txt\" >nul\r\n",
        args_log.display()
    );
    fs::write(&path, body).map_err(|e| format!("write mock-msiexec.cmd: {e}"))?;
    Ok(path)
}

#[test]
fn r026_msi_scan_on_relative_dir_passes_absolute_paths_to_msiexec() -> Result<(), String> {
    let fx = TempDirGuard::new("msi-relative")?;
    let bin_dir = fx.path.join("mock-bin");
    fs::create_dir_all(&bin_dir).map_err(|e| e.to_string())?;
    let args_log = fx.path.join("msiexec-args.log");
    let mock_msiexec = write_mock_msiexec(&bin_dir, &args_log)?;

    let (rel_clean, rel_dirty) = (Path::new("dist/release"), Path::new("dist/dirty-release"));
    let (clean_dir, dirty_dir) = (fx.path.join(rel_clean), fx.path.join(rel_dirty));
    fs::create_dir_all(&clean_dir).map_err(|e| e.to_string())?;
    let clean_msi = clean_dir.join("curvebook-0.1.0-windows-x64.msi");
    fs::write(&clean_msi, b"Clean CurveBook Windows installer payload\n").map_err(|e| e.to_string())?;
    write_sha256sums_for_dir(&clean_dir)?;

    let out = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .current_dir(&fx.path)
        .args(["release-scan", "--report", "scan-report.json", rel_clean.to_str().unwrap()])
        .env("CURVEBOOK_RELEASE_SCAN_MSIEXEC", mock_msiexec.to_str().unwrap())
        .output()
        .map_err(|e| format!("run release-scan: {e}"))?;
    assert!(out.status.success(), "relative msi release-scan failed:\n{}", String::from_utf8_lossy(&out.stderr));

    let logged = fs::read_to_string(&args_log).map_err(|e| e.to_string())?;
    let lines: Vec<&str> = logged.lines().map(str::trim_end).collect();
    let target_arg = lines[3].strip_prefix("TARGETDIR=").unwrap();
    assert_eq!((lines.len(), lines[0], lines[2]), (4, "/a", "/qn"));
    assert!(
        Path::new(lines[1]).is_absolute()
            && Path::new(target_arg).is_absolute()
            && !lines[1].starts_with(r"\\?\")
            && !target_arg.starts_with(r"\\?\")
    );
    assert_eq!(fs::canonicalize(lines[1]).unwrap(), fs::canonicalize(&clean_msi).unwrap());

    fs::create_dir_all(&dirty_dir).map_err(|e| e.to_string())?;
    fs::write(dirty_dir.join("curvebook-0.1.0-windows-x64.msi"), format!("Bundled {} guide\n", join(&["Ori", "gin", "Pro"]))).unwrap();
    write_sha256sums_for_dir(&dirty_dir)?;
    let dirty_out = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .current_dir(&fx.path)
        .args(["release-scan", rel_dirty.to_str().unwrap()])
        .env("CURVEBOOK_RELEASE_SCAN_MSIEXEC", mock_msiexec.to_str().unwrap())
        .output()
        .map_err(|e| e.to_string())?;
    assert!(
        !dirty_out.status.success()
            && String::from_utf8_lossy(&dirty_out.stderr).contains("curvebook-0.1.0-windows-x64.msi!PFiles/CurveBook/README.txt")
    );
    Ok(())
}

#[test]
fn r14_2_cyclonedx_sbom_schema_cleanroom_and_secret_scans_fail_closed() -> Result<(), String> {
    let fx = TempDirGuard::new("r14-2-sbom")?;
    let sbom_name = "curvebook-0.1.0-beta.1.cdx.json";
    for (label, body, expected) in [
        ("invalid-json", "{not valid json\n", "invalid CycloneDX JSON"),
        ("wrong-format", "{\"bomFormat\":\"SPDX\",\"specVersion\":\"2.3\",\"components\":[{\"name\":\"serde\"}]}\n", "bomFormat"),
        ("missing-serial", "{\"bomFormat\":\"CycloneDX\",\"specVersion\":\"1.5\",\"components\":[{\"name\":\"serde\"}]}\n", "serialNumber"),
        (
            "empty-components",
            "{\"bomFormat\":\"CycloneDX\",\"specVersion\":\"1.5\",\"serialNumber\":\"urn:uuid:01234567-89ab-5cde-8f01-23456789abcd\",\"components\":[]}\n",
            "empty `components`",
        ),
    ] {
        seed_single_and_fail(&fx, label, sbom_name, body.as_bytes(), &[sbom_name, expected])?;
    }
    let make_sbom = |extra_comp: serde_json::Value| {
        serde_json::to_vec(&serde_json::json!({
            "bomFormat": "CycloneDX", "specVersion": "1.5", "serialNumber": "urn:uuid:01234567-89ab-5cde-8f01-23456789abcd", "version": 1,
            "metadata": {"component": {"type": "application", "name": "curvebook", "version": "0.1.0-beta.1"}},
            "components": [{"type": "application", "name": "curvebook-cli", "version": "0.1.0-beta.1"}, extra_comp]
        }))
        .unwrap()
    };
    let (leaked_path, leaked_token, vendor_dm) =
        (join(&["path+file:///", "home/", "runner/work/curvebook/crates/math"]), join(&["ghp_", "AbCdEfGh123456"]), join(&["Dot", "mat", "ics"]));
    for (sub, comp, needle) in [
        ("secret-home", serde_json::json!({"name": "curvebook-math", "bom-ref": leaked_path}), "[secrets]"),
        ("secret-token", serde_json::json!({"name": "curvebook-math", "bom-ref": leaked_token}), "[secrets]"),
        ("cleanroom-sbom", serde_json::json!({"name": "curvebook-doc", "copyright": format!("\u{00a9} 2025 {vendor_dm}")}), "[cleanroom]"),
    ] {
        seed_single_and_fail(&fx, sub, sbom_name, &make_sbom(comp), &[sbom_name, needle])?;
    }

    // 4. The shipped `curvebook-cli` component must appear exactly once with the root version (`R0.36`).
    let cli = |version: Option<&str>| match version {
        Some(v) => serde_json::json!({ "type": "application", "name": "curvebook-cli", "version": v }),
        None => serde_json::json!({ "type": "application", "name": "curvebook-cli" }),
    };
    for (label, cli_components, expected) in [
        ("cli-missing", vec![], "missing shipped binary component `curvebook-cli`"),
        ("cli-no-version", vec![cli(None)], "`curvebook-cli` is missing a non-empty `version`"),
        ("cli-empty-version", vec![cli(Some("  "))], "`curvebook-cli` is missing a non-empty `version`"),
        ("cli-duplicate", vec![cli(Some("0.0.9")), cli(Some("0.1.0-beta.1"))], "`curvebook-cli` 2 times"),
        ("cli-mismatch", vec![cli(Some("0.0.9"))], "does not match root version"),
    ] {
        let dir = fx.path.join(label);
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let mut components = cli_components;
        components.push(serde_json::json!({ "type": "library", "name": "serde", "version": "1.0.0" }));
        let sbom = serde_json::to_vec_pretty(&serde_json::json!({
            "bomFormat": "CycloneDX",
            "specVersion": "1.5",
            "serialNumber": "urn:uuid:01234567-89ab-5cde-8f01-23456789abcd",
            "version": 1,
            "metadata": { "component": { "type": "application", "name": "curvebook", "version": "0.1.0-beta.1" } },
            "components": components
        }))
        .map_err(|e| e.to_string())?;
        fs::write(dir.join(sbom_name), sbom).map_err(|e| e.to_string())?;
        write_sha256sums_for_dir(&dir)?;

        let out = run_release_scan(&[dir.to_str().ok_or("non-UTF-8 fixture path")?])?;
        assert!(!out.status.success(), "{label} must fail closed");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains(sbom_name) && stderr.contains(expected), "{label}: {stderr}");
    }
    Ok(())
}

#[test]
fn r028_expect_beta_set_rejects_missing_extra_and_invalid_cli_flags() -> Result<(), String> {
    let ver = "0.1.0-beta.1";
    let expected = [
        format!("curvebook-{ver}-macos-universal.dmg"),
        format!("curvebook-{ver}-macos-universal.mcpb"),
        format!("curvebook-{ver}-windows-x64.msi"),
        format!("curvebook-{ver}-windows-x64.mcpb"),
        format!("curvebook-{ver}-windows-arm64.msi"),
        format!("curvebook-{ver}-windows-arm64.mcpb"),
        format!("curvebook-{ver}-linux-x86_64.tar.gz"),
        format!("curvebook-{ver}-linux-x86_64.mcpb"),
        format!("curvebook-{ver}-linux-aarch64.tar.gz"),
        format!("curvebook-{ver}-linux-aarch64.mcpb"),
        format!("curvebook-{ver}-freebsd-x86_64.tar.gz"),
        format!("curvebook-{ver}.cdx.json"),
        String::from("THIRD-PARTY-LICENSES.html"),
    ];
    let run_case = |label: &str, files: &[String], needles: &[&str]| -> Result<(), String> {
        let fx = TempDirGuard::new(label)?;
        let dir = fx.path.join("release");
        fs::create_dir_all(&dir).unwrap();
        for name in files {
            fs::write(dir.join(name), b"clean stub\n").unwrap();
        }
        fs::write(dir.join("SHA256SUMS.txt"), format!("{}  curvebook-{ver}-macos-universal.dmg\n", "a".repeat(64))).unwrap();
        let out = run_release_scan(&["--expect-beta-set", ver, dir.to_str().unwrap()])?;
        assert!(!out.status.success(), "{label} must fail closed");
        let stderr = String::from_utf8_lossy(&out.stderr);
        for &n in needles {
            assert!(stderr.contains(n), "{label}: missing `{n}` in {stderr}");
        }
        Ok(())
    };

    for omit in ["THIRD-PARTY-LICENSES.html", &format!("curvebook-{ver}.cdx.json")] {
        let subset: Vec<String> = expected.iter().filter(|n| n.as_str() != omit).cloned().collect();
        run_case("missing", &subset, &["missing expected file(s)", omit])?;
    }
    for dropped in [
        format!("curvebook-cli-{ver}-macos-universal.zip"),
        format!("curvebook-{ver}-windows-x86.msi"),
        format!("curvebook-{ver}-windows-x64-portable.zip"),
        format!("curvebook-{ver}-linux-x86_64.deb"),
        format!("curvebook-{ver}-linux-x86_64.rpm"),
        format!("curvebook-{ver}-linux-x86_64.AppImage"),
        format!("curvebook-{ver}-linux-x86_64-cli.tar.gz"),
        format!("curvebook-{ver}-linux-x86_64.AppImage.zsync"),
        format!("curvebook-{ver}-linux-x86_64.flatpak"),
    ] {
        let mut with_extra = expected.to_vec();
        with_extra.push(dropped.clone());
        run_case("extra", &with_extra, &["unexpected extra file(s)", &dropped])?;
    }

    let fx = TempDirGuard::new("bad-cli")?;
    let dir = fx.path.join("release");
    fs::create_dir_all(&dir).unwrap();
    assert!(!run_release_scan(&["--expect-beta-set", ver, "--no-checksums", dir.to_str().unwrap()])?.status.success());
    assert!(!run_release_scan(&["--expect-beta-set", "../bad", dir.to_str().unwrap()])?.status.success());
    Ok(())
}

#[test]
fn r028_packaging_file_presence_and_scripts_enforced() {
    let root = workspace_root().unwrap();
    for removed in [
        "packaging/macos/INSTALLATION.md",
        "packaging/windows/portable.txt",
        "packaging/linux/nfpm.yaml",
        "packaging/linux/postinst.sh",
        "packaging/linux/flatpak-bundle.sh",
        "packaging/linux/flatpak-oci.sh",
        "packaging/linux/flatpak/org.curvebook.CurveBook.bundle.yml",
        "packaging/linux/apprun-test.sh",
    ] {
        assert!(!root.join(removed).exists(), "{removed} must be deleted under R0.28");
    }
    for retained in [
        "packaging/linux/org.curvebook.CurveBook.desktop",
        "packaging/linux/org.curvebook.CurveBook.metainfo.xml.in",
        "packaging/linux/org.curvebook.CurveBook.mime.xml",
        "packaging/linux/install.sh",
        "packaging/linux/uninstall.sh",
        "packaging/linux/smoke-test.sh",
        "packaging/linux/flatpak/org.curvebook.CurveBook.yml",
        "packaging/linux/flatpak/generate-cargo-sources.py",
    ] {
        assert!(root.join(retained).is_file(), "missing retained packaging file {retained}");
    }

    let read = |rel: &str| fs::read_to_string(root.join(rel)).unwrap();
    let win_pkg = read("packaging/windows/package.ps1");
    assert!(!win_pkg.contains("i686-pc-windows-msvc") && !win_pkg.contains("portable"));
    assert!(!read("packaging/windows/test-install-policy.ps1").contains("'x86'"));
    let policy_wxi = read("packaging/windows/install-policy.wxi");
    assert!(
        !policy_wxi.contains("$(sys.BUILDARCH) = x86")
            && policy_wxi.contains("[%ProgramW6432]\\CurveBook\\")
            && policy_wxi.contains("[%ProgramFiles]\\CurveBook\\")
    );
    assert!(!read("packaging/windows/check-install-policy.ps1").contains("VersionNT64"));
    let policy_json = read("packaging/windows/install-policy.json");
    for guid in ["570875D8-A8A5-4335-8646-C8CE385B27BD", "30074268-38AD-4435-82B7-E2E8948273F9", "5BFAC2A4-683C-40C9-B561-298D76308811"] {
        assert!(policy_json.contains(guid), "install-policy.json must preserve GUID {guid}");
    }
    let linux_pkg = read("packaging/linux/package.sh");
    assert!(
        !linux_pkg.contains("zsync")
            && !linux_pkg.contains("nfpm")
            && !linux_pkg.contains("--formats")
            && !linux_pkg.contains("appimagetool")
            && linux_pkg.contains("BASENAME=\"curvebook-$VERSION-linux-$ARCH\"")
            && linux_pkg.contains("copy_font_licences \"$STAGE/share/doc/curvebook\"")
            && linux_pkg.contains("install.sh")
            && linux_pkg.contains("uninstall.sh")
    );
    let macos_pkg = read("packaging/macos/package.sh");
    assert!(
        !macos_pkg.contains("CLI_ZIP")
            && !macos_pkg.contains("curvebook-cli-$VERSION")
            && macos_pkg.contains("--require-signing")
            && macos_pkg.contains("DMG=\"$DIST/curvebook-$VERSION-macos-$ARCH.dmg\"")
    );
}

#[test]
fn r028_r026_r810_r811_release_workflow_gates_enforced() {
    let root = workspace_root().unwrap();
    let release_yml = fs::read_to_string(root.join(".github/workflows/release.yml")).unwrap();
    for forbidden in [
        "i686-pc-windows-msvc",
        "nfpm",
        "flatpak",
        "zsync",
        "portable",
        "AppImage",
        "squashfs-tools",
        "No APPLE_CERTIFICATE configured; using ad-hoc signing.",
    ] {
        assert!(!release_yml.contains(forbidden), "release.yml still mentions `{forbidden}`");
    }
    for secret in [
        "WINDOWS_CERTIFICATE",
        "WINDOWS_CERTIFICATE_PASSWORD",
        "AZURE_TENANT_ID",
        "AZURE_CLIENT_ID",
        "AZURE_CLIENT_SECRET",
        "AZURE_SIGNING_ENDPOINT",
        "AZURE_SIGNING_ACCOUNT",
        "AZURE_CERT_PROFILE",
        "CERTUM_EMAIL",
        "CERTUM_TOTP_SECRET",
        "CERTUM_CARD",
        "CERTUM_ALIAS",
    ] {
        let needle = format!("{secret}: ${{{{ github.event_name != 'schedule' && !inputs.alpha && secrets.{secret} || '' }}}}");
        assert!(release_yml.contains(&needle), "missing schedule guard for `{secret}` in release.yml");
    }
    for required in [
        "runner: ubuntu-24.04",
        "runner: ubuntu-24.04-arm",
        "fonts-inter-variable",
        "CURVEBOOK_FONTS_REQUIRED: \"1\"",
        "./packaging/linux/smoke-test.sh --skip-headless --check-help --check-glibc dist/release",
        "--font-licenses-dir \"target/linux-package/curvebook-${CURVEBOOK_VERSION}-linux-${MATRIX_ARCH}/share/doc/curvebook\"",
        "arch: [x64, arm64]",
        "targets: x86_64-pc-windows-msvc",
        "targets: aarch64-pc-windows-msvc",
        "needs.windows-x64.outputs.curvebook_sha256",
        "needs.windows-arm64.outputs.curvebook_sha256",
        "APPLE_CERTIFICATE",
        "APPLE_CERTIFICATE_PASSWORD",
        "KEYCHAIN_PASSWORD",
        "APPLE_ID",
        "APPLE_PASSWORD",
        "APPLE_TEAM_ID",
        "./packaging/macos/package.sh --arch universal --require-signing",
        "./packaging/macos/verify.sh --arch universal --require-notarized",
        "./packaging/verify-release-ref.sh",
        "./packaging/check-draft-binding.sh",
        "macos-sign:",
        "jsign-tool:",
        "windows-sign:",
        "name: windows-jsign-jar",
        "Verify pinned Jsign JAR SHA-256",
        "bf6b57a77b2bb16920e53144cde8eb55c985c5ac45d4557994ea4d6f280b9a42",
        "smoke-linux:",
        "smoke-macos:",
        "smoke-windows:",
        "./packaging/linux/smoke-test.sh dist/release",
        "./packaging/macos/smoke-test.sh --require-notarized dist/release",
        "./packaging/windows/smoke-test.ps1 -ReleaseDir dist/release -Arch $env:MATRIX_ARCH",
        "./packaging/windows/smoke-test.ps1 -ReleaseDir dist/release -Arch $env:MATRIX_ARCH -RequireSigned",
        "max-parallel: 1",
        "environment: release",
        "name: macos-unsigned-binaries",
        "name: windows-unsigned-${{ matrix.arch }}",
        "needs: [git-sources, linux, macos, macos-sign, windows-x64, windows-arm64, windows-sign, freebsd, smoke-linux, smoke-macos, smoke-windows]",
        "name: scan-report-linux-${{ matrix.arch }}",
        "name: scan-report-macos-universal",
        "name: scan-report-windows-${{ matrix.arch }}",
        "name: scan-report-freebsd-x86_64",
        "--expect-beta-set \"$ver\"",
        "--cross-os-reports dist/scan-reports",
        "pattern: scan-report-*",
        "cargo install --locked cargo-cyclonedx --version 0.5.10",
        "./packaging/sbom.sh sbom",
        "release-scan --no-checksums sbom",
        "name: cyclonedx-sbom",
        "uses: actions/attest@1e69f48acb82d1966a394da916b4c1698aa569d6",
        "--predicate-type https://cyclonedx.org/bom",
    ] {
        assert!(release_yml.contains(required), "release.yml missing `{required}`");
    }
    let smoke_test = fs::read_to_string(root.join("packaging/linux/smoke-test.sh")).unwrap();
    assert!(smoke_test.contains("CURVEBOOK_MAX_GLIBC"), "smoke-test.sh must enforce the Linux GLIBC ceiling");
    let mcpb_tpl: serde_json::Value = serde_json::from_str(&fs::read_to_string(root.join("packaging/mcpb/server.json.in")).unwrap()).unwrap();
    let mcpb_desc = mcpb_tpl.get("description").and_then(serde_json::Value::as_str).unwrap_or("");
    assert!(!mcpb_desc.is_empty() && mcpb_desc.len() <= 100, "MCP Registry description must be 1..=100 chars (got {})", mcpb_desc.len());
    assert!(!fs::read_to_string(root.join("Cargo.toml")).unwrap().contains("cargo-cyclonedx"));
    assert!(!fs::read_to_string(root.join("Cargo.lock")).unwrap().contains("name = \"cargo-cyclonedx\""));

    let check_draft_sh = fs::read_to_string(root.join("packaging/check-draft-binding.sh")).unwrap();
    assert!(
        check_draft_sh.contains("./packaging/verify-draft-binding.sh"),
        "packaging/check-draft-binding.sh must invoke ./packaging/verify-draft-binding.sh"
    );
    let attest_pos = release_yml.find("actions/attest-build-provenance@").expect("release.yml must invoke actions/attest-build-provenance");
    let upload_pos = release_yml.find("gh release upload").expect("release.yml must invoke gh release upload");
    let binding_positions: Vec<usize> = release_yml.match_indices("./packaging/check-draft-binding.sh").map(|(idx, _)| idx).collect();
    assert!(
        binding_positions.iter().any(|&pos| pos < attest_pos),
        "release.yml must invoke ./packaging/check-draft-binding.sh before actions/attest-build-provenance"
    );
    assert!(
        binding_positions.iter().any(|&pos| pos > attest_pos && pos < upload_pos),
        "release.yml must re-run ./packaging/check-draft-binding.sh between attestation and gh release upload"
    );
    assert!(release_yml.contains("--target \"$EXPECTED_SHA\""), "gh release create must bind new draft releases to --target \"$EXPECTED_SHA\"");

    // CB-625: Maven must never execute inside the credentialed windows-sign job.
    let win_sign_start = release_yml.find("\n  windows-sign:\n").expect("release.yml must define windows-sign");
    let win_sign_tail = release_yml.get(win_sign_start..).expect("valid utf-8 boundary");
    let freebsd_rel = win_sign_tail.find("\n  freebsd:\n").expect("release.yml must define freebsd after windows-sign");
    let win_sign_block = win_sign_tail.get(..freebsd_rel).expect("valid utf-8 boundary");
    assert!(!win_sign_block.contains("mvn"), "windows-sign must not run Maven inside environment: release (CB-625)");
    assert!(
        win_sign_block.contains("bf6b57a77b2bb16920e53144cde8eb55c985c5ac45d4557994ea4d6f280b9a42"),
        "windows-sign must verify the pinned reproducible jsign.jar SHA-256 before signing (CB-625)"
    );
}

#[cfg(unix)]
#[test]
fn r14_2_sbom_script_merges_desktop_and_cli_normalizes_paths_and_passes_release_scan() -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;

    let root = workspace_root()?;
    let sbom_sh = root.join("packaging/sbom.sh");
    assert!(sbom_sh.is_file(), "missing packaging/sbom.sh");

    let fx = TempDirGuard::new("r14-2-sbom-script")?;
    let (fake_repo, bin_dir, out_dir) = (fx.path.join("repo"), fx.path.join("mock-bin"), fx.path.join("sbom-out"));
    for d in ["packaging", "apps/curvebook", "apps/curvebook-cli", "crates/math"] {
        fs::create_dir_all(fake_repo.join(d)).map_err(|e| e.to_string())?;
    }
    fs::create_dir_all(&bin_dir).map_err(|e| e.to_string())?;
    fs::create_dir_all(&out_dir).map_err(|e| e.to_string())?;
    let staged_sbom_sh = fake_repo.join("packaging/sbom.sh");
    fs::copy(&sbom_sh, &staged_sbom_sh).map_err(|e| e.to_string())?;
    fs::copy(root.join("packaging/env.sh"), fake_repo.join("packaging/env.sh")).map_err(|e| e.to_string())?;
    fs::write(fake_repo.join("Cargo.toml"), "[workspace]\n[workspace.package]\nversion = \"0.1.0-beta.1\"\n").map_err(|e| e.to_string())?;

    let ws_posix = fs::canonicalize(&fake_repo).map_err(|e| e.to_string())?.to_string_lossy().into_owned();
    let mock_cargo = bin_dir.join("cargo");
    let desk_json = serde_json::json!({
        "bomFormat": "CycloneDX", "specVersion": "1.5", "version": 1,
        "metadata": {"timestamp": "2026-11-25T00:00:00Z", "component": {"type": "application", "bom-ref": format!("path+file://{ws_posix}/apps/curvebook#0.1.0-beta.1"), "name": "curvebook", "version": "0.1.0-beta.1", "purl": "pkg:cargo/curvebook@0.1.0-beta.1?download_url=file://."}},
        "components": [
            {"type": "library", "bom-ref": format!("path+file://{ws_posix}/crates/math#curvebook-math@0.1.0-beta.1"), "name": "curvebook-math", "version": "0.1.0-beta.1", "purl": "pkg:cargo/curvebook-math@0.1.0-beta.1?download_url=file://../../crates/math"},
            {"type": "library", "bom-ref": "registry+https://github.com/rust-lang/crates.io-index#serde@1.0.219", "name": "serde", "version": "1.0.219", "purl": "pkg:cargo/serde@1.0.219"}
        ],
        "dependencies": [{"ref": format!("path+file://{ws_posix}/apps/curvebook#0.1.0-beta.1"), "dependsOn": [format!("path+file://{ws_posix}/crates/math#curvebook-math@0.1.0-beta.1")]}]
    });
    let cli_json = serde_json::json!({
        "bomFormat": "CycloneDX", "specVersion": "1.5", "version": 1,
        "metadata": {"timestamp": "2026-11-25T00:00:00Z", "component": {"type": "application", "bom-ref": format!("path+file://{ws_posix}/apps/curvebook-cli#0.1.0-beta.1"), "name": "curvebook-cli", "version": "0.1.0-beta.1", "purl": "pkg:cargo/curvebook-cli@0.1.0-beta.1?download_url=file://."}},
        "components": [
            {"type": "library", "bom-ref": format!("path+file://{ws_posix}/crates/mcp#curvebook-mcp@0.1.0-beta.1"), "name": "curvebook-mcp", "version": "0.1.0-beta.1", "purl": "pkg:cargo/curvebook-mcp@0.1.0-beta.1?download_url=file://../../crates/mcp"},
            {"type": "library", "bom-ref": "registry+https://github.com/rust-lang/crates.io-index#serde@1.0.219", "name": "serde", "version": "1.0.219", "purl": "pkg:cargo/serde@1.0.219"}
        ],
        "dependencies": [{"ref": format!("path+file://{ws_posix}/apps/curvebook-cli#0.1.0-beta.1"), "dependsOn": [format!("path+file://{ws_posix}/crates/mcp#curvebook-mcp@0.1.0-beta.1")]}]
    });
    let mock_body = format!(
        "#!/usr/bin/env bash\nset -euo pipefail\nmanifest=\"\"; override=\"\"\nwhile [[ $# -gt 0 ]]; do\n  case \"$1\" in --manifest-path) manifest=\"$2\"; shift 2 ;; --override-filename) override=\"$2\"; shift 2 ;; *) shift ;; esac\ndone\nws=\"$(dirname \"$manifest\")\"\ncat > \"$ws/apps/curvebook/$override.json\" <<'JSON'\n{desk_json}\nJSON\ncat > \"$ws/apps/curvebook-cli/$override.json\" <<'JSON'\n{cli_json}\nJSON\nprintf '{{}}\\n' > \"$ws/crates/math/$override.json\"\n"
    );
    fs::write(&mock_cargo, mock_body).map_err(|e| e.to_string())?;
    let mut perms = fs::metadata(&mock_cargo).map_err(|e| e.to_string())?.permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&mock_cargo, perms).map_err(|e| e.to_string())?;

    let path_env = format!("{}:{}", bin_dir.display(), std::env::var("PATH").unwrap_or_default());
    let run = Command::new("bash")
        .args([staged_sbom_sh.to_str().unwrap(), out_dir.to_str().unwrap()])
        .current_dir(&fake_repo)
        .env("PATH", &path_env)
        .env("CURVEBOOK_VERSION", "0.1.0-beta.1")
        .env("SOURCE_DATE_EPOCH", "1764076800")
        .output()
        .map_err(|e| format!("run packaging/sbom.sh: {e}"))?;
    assert!(run.status.success(), "sbom.sh failed:\n{}\n{}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));

    for dir in ["apps/curvebook", "apps/curvebook-cli", "crates/math"] {
        assert!(fs::read_dir(fake_repo.join(dir)).unwrap().next().is_none(), "leftover scratch files in {dir}");
    }
    let raw = fs::read_to_string(out_dir.join("curvebook-0.1.0-beta.1.cdx.json")).map_err(|e| e.to_string())?;
    assert!(!raw.contains(&ws_posix) && !raw.contains("download_url=file://"), "SBOM leaked local path: {raw}");
    let parsed: serde_json::Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
    assert_eq!(
        (&parsed["bomFormat"], &parsed["specVersion"], &parsed["metadata"]["component"]["bom-ref"]),
        (&serde_json::json!("CycloneDX"), &serde_json::json!("1.5"), &serde_json::json!("workspace:apps/curvebook#0.1.0-beta.1"))
    );
    let serial = parsed["serialNumber"].as_str().ok_or("SBOM missing string serialNumber")?;
    assert!(serial.starts_with("urn:uuid:") && serial.len() == 45, "unexpected CycloneDX serialNumber: {serial}");
    let comp_names: Vec<&str> = parsed["components"].as_array().unwrap().iter().filter_map(|c| c["name"].as_str()).collect();
    assert_eq!(comp_names, vec!["curvebook-cli", "curvebook-math", "curvebook-mcp", "serde"]);

    // Second invocation on identical inputs must produce a byte-for-byte identical SBOM (including serialNumber).
    let out_dir_2 = fx.path.join("sbom-out-2");
    fs::create_dir_all(&out_dir_2).map_err(|e| e.to_string())?;
    let run2 = Command::new("bash")
        .args([staged_sbom_sh.to_str().unwrap(), out_dir_2.to_str().unwrap()])
        .current_dir(&fake_repo)
        .env("PATH", &path_env)
        .env("CURVEBOOK_VERSION", "0.1.0-beta.1")
        .env("SOURCE_DATE_EPOCH", "1764076800")
        .output()
        .map_err(|e| format!("rerun packaging/sbom.sh: {e}"))?;
    assert!(run2.status.success(), "sbom.sh rerun failed:\n{}\n{}", String::from_utf8_lossy(&run2.stdout), String::from_utf8_lossy(&run2.stderr));
    let raw2 = fs::read_to_string(out_dir_2.join("curvebook-0.1.0-beta.1.cdx.json")).map_err(|e| e.to_string())?;
    assert_eq!(raw, raw2, "sbom.sh output (including serialNumber) must be deterministic");

    let scan = run_release_scan(&["--no-checksums", out_dir.to_str().unwrap()])?;
    assert!(scan.status.success(), "release-scan rejected generated SBOM:\n{}", String::from_utf8_lossy(&scan.stderr));
    Ok(())
}

#[cfg(unix)]
#[test]
fn r810_macos_package_sh_fails_closed_when_signing_required_without_credentials() {
    let pkg_sh = workspace_root().unwrap().join("packaging/macos/package.sh");
    let run_pkg = |extra: &[(&str, &str)]| {
        let mut cmd = Command::new("bash");
        cmd.arg(&pkg_sh).args(["--arch", "universal", "--require-signing", "--skip-build"]);
        for k in ["MACOS_SIGN_IDENTITY", "APPLE_ID", "APPLE_PASSWORD", "APPLE_TEAM_ID"] {
            cmd.env_remove(k);
        }
        for &(k, v) in extra {
            cmd.env(k, v);
        }
        cmd.output().unwrap()
    };
    let missing_id = run_pkg(&[]);
    assert!(!missing_id.status.success() && String::from_utf8_lossy(&missing_id.stderr).contains("MACOS_SIGN_IDENTITY"));
    let missing_notary = run_pkg(&[("MACOS_SIGN_IDENTITY", "Developer ID Application: Test"), ("APPLE_ID", "test@example.com")]);
    assert!(!missing_notary.status.success() && String::from_utf8_lossy(&missing_notary.stderr).contains("APPLE_PASSWORD"));
}

#[cfg(unix)]
#[test]
fn linux_ofl_font_staging_prefers_inter_variable_and_fails_closed_when_required() -> Result<(), String> {
    let root = workspace_root()?;
    let pkg_sh = root.join("packaging/linux/package.sh");
    let pkg_text = fs::read_to_string(&pkg_sh).map_err(|e| format!("read {}: {e}", pkg_sh.display()))?;
    let fn_start = pkg_text.find("stage_linux_ofl_fonts() {").ok_or("missing stage_linux_ofl_fonts in packaging/linux/package.sh")?;
    let fn_tail = pkg_text.get(fn_start..).ok_or("stage_linux_ofl_fonts start out of bounds")?;
    let fn_end = fn_tail.find("\n}\n").ok_or("unterminated stage_linux_ofl_fonts function")? + 3;
    let fn_def = fn_tail.get(..fn_end).ok_or("stage_linux_ofl_fonts end out of bounds")?;

    let fx = TempDirGuard::new("linux-ofl-fonts")?;
    let harness = fx.path.join("run-stage.sh");
    let harness_src = format!(
        "#!/usr/bin/env bash\nset -euo pipefail\nwarn() {{ echo \"warning: $*\" >&2; }}\n{fn_def}\nstage_linux_ofl_fonts \"$1\"\nprintf 'FONTS_DIR=%s\\nREQUIRED=%s\\n' \"${{CURVEBOOK_FONTS_DIR:-}}\" \"${{CURVEBOOK_FONTS_REQUIRED:-}}\"\n"
    );
    fs::write(&harness, harness_src).map_err(|e| e.to_string())?;

    let write_file = |path: PathBuf, bytes: &[u8]| -> Result<(), String> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        fs::write(path, bytes).map_err(|e| e.to_string())
    };
    let run_stage = |sysroot: &Path, target_dir: &Path, required: Option<&str>| -> Result<std::process::Output, String> {
        let mut cmd = Command::new("bash");
        cmd.arg(&harness)
            .arg(sysroot)
            .env("CARGO_TARGET_DIR", target_dir)
            .env_remove("CURVEBOOK_FONTS_DIR")
            .env_remove("CURVEBOOK_FONTS_REQUIRED")
            .env_remove("GITHUB_ACTIONS");
        if let Some(v) = required {
            cmd.env("CURVEBOOK_FONTS_REQUIRED", v);
        }
        cmd.output().map_err(|e| format!("run stage_linux_ofl_fonts harness: {e}"))
    };

    // 1. Both fonts-inter-variable and fonts-liberation installed: prefers Inter Variable (`inter-vf/InterVariable.ttf`).
    let both_root = fx.path.join("sysroot-both");
    let both_target = fx.path.join("target-both");
    fs::create_dir_all(&both_target).map_err(|e| e.to_string())?;
    write_file(both_root.join("usr/share/doc/fonts-inter-variable/copyright"), b"License: OFL-1.1\nSIL Open Font License\n")?;
    write_file(both_root.join("usr/share/fonts/truetype/inter-vf/InterVariable.ttf"), b"\x00\x01\x00\x00inter-vf")?;
    write_file(both_root.join("usr/share/doc/fonts-liberation/copyright"), b"License: SIL-OFL-1.1\nSIL Open Font License\n")?;
    write_file(both_root.join("usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf"), b"\x00\x01\x00\x00lib-reg")?;
    let both_out = run_stage(&both_root, &both_target, Some("1"))?;
    assert!(
        both_out.status.success(),
        "fonts-inter-variable staging failed:\n{}\n{}",
        String::from_utf8_lossy(&both_out.stdout),
        String::from_utf8_lossy(&both_out.stderr)
    );
    let both_stdout = String::from_utf8_lossy(&both_out.stdout);
    let both_stderr = String::from_utf8_lossy(&both_out.stderr);
    assert!(both_stderr.is_empty(), "expected zero warnings when staging fonts-inter-variable, got:\n{both_stderr}");
    assert!(both_stdout.contains("staged Linux SIL OFL UI face (Inter)"), "unexpected stdout:\n{both_stdout}");
    assert!(both_stdout.contains("REQUIRED=1"), "expected CURVEBOOK_FONTS_REQUIRED=1:\n{both_stdout}");
    let stage_dir = both_target.join("linux-fonts-stage");
    assert_eq!(fs::read_to_string(stage_dir.join("fonts/manifest.txt")).map_err(|e| e.to_string())?, "ui Inter/InterVariable.ttf\n");
    assert!(stage_dir.join("fonts/Inter/InterVariable.ttf").is_file());
    assert!(stage_dir.join("fonts/Inter/OFL.txt").is_file());

    // 2. Static fonts-inter (.otf) fallback stages Regular + SemiBold + Bold.
    let otf_root = fx.path.join("sysroot-inter-otf");
    let otf_target = fx.path.join("target-inter-otf");
    fs::create_dir_all(&otf_target).map_err(|e| e.to_string())?;
    write_file(otf_root.join("usr/share/doc/fonts-inter/copyright"), b"License: OFL-1.1\nSIL Open Font License\n")?;
    for face in ["Inter-Regular.otf", "Inter-SemiBold.otf", "Inter-Bold.otf"] {
        write_file(otf_root.join("usr/share/fonts/opentype/inter").join(face), b"OTTOinter")?;
    }
    let otf_out = run_stage(&otf_root, &otf_target, Some("1"))?;
    assert!(otf_out.status.success(), "static fonts-inter staging failed: {}", String::from_utf8_lossy(&otf_out.stderr));
    let otf_manifest = fs::read_to_string(otf_target.join("linux-fonts-stage/fonts/manifest.txt")).map_err(|e| e.to_string())?;
    assert_eq!(otf_manifest, "ui Inter/Inter-Regular.otf\nui Inter/Inter-SemiBold.otf\nui Inter/Inter-Bold.otf\n");

    // 3. Empty sysroot (like bare ubuntu-24.04-arm) fails closed when CURVEBOOK_FONTS_REQUIRED=1.
    let empty_root = fx.path.join("sysroot-empty");
    let empty_target = fx.path.join("target-empty");
    fs::create_dir_all(&empty_root).map_err(|e| e.to_string())?;
    fs::create_dir_all(&empty_target).map_err(|e| e.to_string())?;
    let req_fail = run_stage(&empty_root, &empty_target, Some("1"))?;
    assert!(!req_fail.status.success(), "expected fail-closed exit when CURVEBOOK_FONTS_REQUIRED=1 and no font installed");
    let req_stderr = String::from_utf8_lossy(&req_fail.stderr);
    assert!(
        req_stderr.contains("CURVEBOOK_FONTS_REQUIRED=1") && req_stderr.contains("fonts-inter-variable"),
        "expected actionable error naming CURVEBOOK_FONTS_REQUIRED and fonts-inter-variable:\n{req_stderr}"
    );

    // 4. Empty sysroot without CURVEBOOK_FONTS_REQUIRED warns and leaves CURVEBOOK_FONTS_DIR unset.
    let opt_warn = run_stage(&empty_root, &empty_target, None)?;
    assert!(opt_warn.status.success(), "expected graceful fallback without CURVEBOOK_FONTS_REQUIRED");
    assert!(String::from_utf8_lossy(&opt_warn.stderr).contains("no installed SIL OFL UI face"));
    assert!(String::from_utf8_lossy(&opt_warn.stdout).contains("FONTS_DIR=\n"));

    // 5. packaging/mcpb/package.py --font-licenses-dir bundles OFL-*.txt and fails closed when missing.
    let fake_cli = fx.path.join("curvebook-cli");
    write_file(fake_cli.clone(), b"\x7fELF_clean_cli_stub")?;
    let lic_dir = fx.path.join("font-lics");
    write_file(lic_dir.join("OFL-Inter.txt"), b"SIL Open Font License 1.1\nCopyright (c) The Inter Project Authors\n")?;
    let licenses_html = fx.path.join("THIRD-PARTY-LICENSES.html");
    write_file(licenses_html.clone(), b"<!doctype html><html><title>CurveBook Third-Party Licenses</title></html>\n")?;
    let mcpb_out = fx.path.join("mcpb-out");
    fs::create_dir_all(&mcpb_out).map_err(|e| e.to_string())?;
    let version = env!("CARGO_PKG_VERSION");
    let mcpb_ok = Command::new("python3")
        .arg(root.join("packaging/mcpb/package.py"))
        .args(["--platform", "linux", "--arch", "aarch64", "--version", version, "--binary"])
        .arg(&fake_cli)
        .arg("--output-dir")
        .arg(&mcpb_out)
        .arg("--font-licenses-dir")
        .arg(&lic_dir)
        .arg("--licenses-html")
        .arg(&licenses_html)
        .output()
        .map_err(|e| format!("run packaging/mcpb/package.py: {e}"))?;
    assert!(mcpb_ok.status.success(), "mcpb package.py failed:\n{}", String::from_utf8_lossy(&mcpb_ok.stderr));
    let mcpb_path = mcpb_out.join(format!("curvebook-{version}-linux-aarch64.mcpb"));
    let mcpb_bytes = fs::read(&mcpb_path).map_err(|e| e.to_string())?;
    let archive = rawzip::ZipArchive::from_slice(&mcpb_bytes).map_err(|e| format!("parse mcpb zip: {e}"))?;
    let mut has_ofl = false;
    let mut entries = archive.entries();
    while let Some(entry) = entries.next_entry().map_err(|e| format!("read zip entry: {e}"))? {
        if entry.file_path().as_bytes() == b"docs/OFL-Inter.txt" {
            has_ofl = true;
            break;
        }
    }
    assert!(has_ofl, "expected docs/OFL-Inter.txt inside Linux .mcpb archive");
    let scan = run_release_scan(&["--no-checksums", mcpb_out.to_str().ok_or("non-UTF-8 path")?])?;
    assert!(scan.status.success(), "release-scan rejected Linux .mcpb with OFL-Inter.txt:\n{}", String::from_utf8_lossy(&scan.stderr));

    let empty_lic_dir = fx.path.join("font-lics-empty");
    fs::create_dir_all(&empty_lic_dir).map_err(|e| e.to_string())?;
    let mcpb_fail = Command::new("python3")
        .arg(root.join("packaging/mcpb/package.py"))
        .args(["--platform", "linux", "--arch", "aarch64", "--version", version, "--binary"])
        .arg(&fake_cli)
        .arg("--output-dir")
        .arg(&mcpb_out)
        .arg("--font-licenses-dir")
        .arg(&empty_lic_dir)
        .arg("--licenses-html")
        .arg(&licenses_html)
        .output()
        .map_err(|e| format!("run packaging/mcpb/package.py empty check: {e}"))?;
    assert!(
        !mcpb_fail.status.success() && String::from_utf8_lossy(&mcpb_fail.stderr).contains("OFL-*.txt"),
        "expected fail-closed error when --font-licenses-dir has no OFL-*.txt: {}",
        String::from_utf8_lossy(&mcpb_fail.stderr)
    );

    // HV-348: missing THIRD-PARTY-LICENSES.html must fail closed in packaging/mcpb/package.py.
    let missing_lic_html = fx.path.join("nonexistent-THIRD-PARTY-LICENSES.html");
    let mcpb_no_lic = Command::new("python3")
        .arg(root.join("packaging/mcpb/package.py"))
        .args(["--platform", "linux", "--arch", "aarch64", "--version", version, "--binary"])
        .arg(&fake_cli)
        .arg("--output-dir")
        .arg(&mcpb_out)
        .arg("--font-licenses-dir")
        .arg(&lic_dir)
        .arg("--licenses-html")
        .arg(&missing_lic_html)
        .output()
        .map_err(|e| format!("run packaging/mcpb/package.py missing licenses check: {e}"))?;
    assert!(
        !mcpb_no_lic.status.success() && String::from_utf8_lossy(&mcpb_no_lic.stderr).contains("THIRD-PARTY-LICENSES.html"),
        "expected fail-closed error when THIRD-PARTY-LICENSES.html is missing: {}",
        String::from_utf8_lossy(&mcpb_no_lic.stderr)
    );

    Ok(())
}

#[cfg(unix)]
#[test]
fn linux_tarball_install_and_uninstall_scripts_handle_spaces_and_preserve_user_data() -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;

    let root = workspace_root()?;
    let fx = TempDirGuard::new("linux-tarball-install")?;
    let archive_root = fx.path.join("curvebook-0.1.0-beta.4-linux-x86_64");
    for rel in [
        "bin",
        "share/applications",
        "share/metainfo",
        "share/mime/packages",
        "share/thumbnailers",
        "share/icons/hicolor/256x256/apps",
        "share/icons/hicolor/scalable/apps",
        "share/doc/curvebook",
    ] {
        fs::create_dir_all(archive_root.join(rel)).map_err(|e| e.to_string())?;
    }

    for bin in ["curvebook", "curvebook-cli"] {
        let p = archive_root.join("bin").join(bin);
        fs::write(&p, format!("#!/bin/sh\necho \"{bin} 0.1.0-beta.4\"\n")).map_err(|e| e.to_string())?;
        fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
    }
    fs::copy(root.join("packaging/linux/install.sh"), archive_root.join("install.sh")).map_err(|e| e.to_string())?;
    fs::copy(root.join("packaging/linux/uninstall.sh"), archive_root.join("uninstall.sh")).map_err(|e| e.to_string())?;
    fs::copy(root.join("packaging/linux/org.curvebook.CurveBook.desktop"), archive_root.join("share/applications/org.curvebook.CurveBook.desktop"))
        .map_err(|e| e.to_string())?;
    fs::copy(root.join("packaging/linux/org.curvebook.CurveBook.mime.xml"), archive_root.join("share/mime/packages/org.curvebook.CurveBook.xml"))
        .map_err(|e| e.to_string())?;
    fs::copy(
        root.join("packaging/linux/org.curvebook.CurveBook.thumbnailer"),
        archive_root.join("share/thumbnailers/org.curvebook.CurveBook.thumbnailer"),
    )
    .map_err(|e| e.to_string())?;
    fs::write(archive_root.join("share/metainfo/org.curvebook.CurveBook.metainfo.xml"), b"<component/>\n").map_err(|e| e.to_string())?;
    fs::write(archive_root.join("share/icons/hicolor/256x256/apps/org.curvebook.CurveBook.png"), b"\x89PNG\r\n\x1a\n").map_err(|e| e.to_string())?;
    fs::write(archive_root.join("share/icons/hicolor/scalable/apps/org.curvebook.CurveBook.svg"), b"<svg/>\n").map_err(|e| e.to_string())?;
    fs::write(archive_root.join("share/doc/curvebook/OFL-Inter.txt"), b"SIL Open Font License 1.1\n").map_err(|e| e.to_string())?;

    // 1. Default HOME install with a space in HOME: Exec= must quote the path and TryExec= must point to the binary.
    let home_space = fx.path.join("my lab home");
    let config_dir = fx.path.join("my config");
    fs::create_dir_all(config_dir.join("curvebook")).map_err(|e| e.to_string())?;
    let user_prefs = config_dir.join("curvebook/preferences.json");
    fs::write(&user_prefs, b"{\"theme\":\"dark\"}\n").map_err(|e| e.to_string())?;

    let dry = Command::new("sh")
        .arg(archive_root.join("install.sh"))
        .arg("--dry-run")
        .env("HOME", &home_space)
        .env_remove("XDG_DATA_HOME")
        .output()
        .map_err(|e| format!("dry-run install.sh: {e}"))?;
    assert!(dry.status.success(), "install.sh --dry-run failed: {}", String::from_utf8_lossy(&dry.stderr));
    assert!(!home_space.join(".local/bin/curvebook").exists(), "--dry-run must not write files");

    for run_idx in 0..2 {
        let out = Command::new("sh")
            .arg(archive_root.join("install.sh"))
            .env("HOME", &home_space)
            .env("XDG_CONFIG_HOME", &config_dir)
            .env_remove("XDG_DATA_HOME")
            .output()
            .map_err(|e| format!("install.sh pass {run_idx}: {e}"))?;
        assert!(
            out.status.success(),
            "install.sh pass {run_idx} failed:\n{}\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }

    let installed_gui = home_space.join(".local/bin/curvebook");
    let installed_cli = home_space.join(".local/bin/curvebook-cli");
    let installed_desktop = home_space.join(".local/share/applications/org.curvebook.CurveBook.desktop");
    let installed_thumbnailer = home_space.join(".local/share/thumbnailers/org.curvebook.CurveBook.thumbnailer");
    let installed_uninstall = home_space.join(".local/share/curvebook/uninstall.sh");
    assert!(
        installed_gui.is_file()
            && installed_cli.is_file()
            && installed_desktop.is_file()
            && installed_thumbnailer.is_file()
            && installed_uninstall.is_file()
    );
    assert!(home_space.join(".local/share/icons/hicolor/256x256/apps/org.curvebook.CurveBook.png").is_file());
    assert!(home_space.join(".local/share/icons/hicolor/scalable/apps/org.curvebook.CurveBook.svg").is_file());
    assert!(home_space.join(".local/share/doc/curvebook/OFL-Inter.txt").is_file());

    let desktop_text = fs::read_to_string(&installed_desktop).map_err(|e| e.to_string())?;
    let expected_exec = format!("Exec=\"{}\" -- %F", installed_gui.display());
    let expected_new_win = format!("Exec=\"{}\" --new-instance", installed_gui.display());
    let expected_try_exec = format!("TryExec={}", installed_gui.display());
    assert!(desktop_text.contains(&expected_exec), "expected quoted Exec= `{expected_exec}` in:\n{desktop_text}");
    assert!(desktop_text.contains(&expected_new_win), "expected quoted NewWindow Exec= `{expected_new_win}` in:\n{desktop_text}");
    assert!(desktop_text.contains(&expected_try_exec), "expected TryExec= `{expected_try_exec}` in:\n{desktop_text}");
    if let Ok(val) = Command::new("desktop-file-validate").arg(&installed_desktop).output() {
        assert!(val.status.success(), "desktop-file-validate rejected installed desktop file:\n{}", String::from_utf8_lossy(&val.stdout));
    }

    // Uninstall removes all CurveBook-owned files and preserves user preferences.
    let uninst = Command::new("sh")
        .arg(&installed_uninstall)
        .env("HOME", &home_space)
        .env("XDG_CONFIG_HOME", &config_dir)
        .env_remove("XDG_DATA_HOME")
        .output()
        .map_err(|e| format!("uninstall.sh: {e}"))?;
    assert!(uninst.status.success(), "uninstall.sh failed:\n{}", String::from_utf8_lossy(&uninst.stderr));
    for gone in [
        installed_gui,
        installed_cli,
        installed_desktop,
        installed_thumbnailer,
        installed_uninstall,
        home_space.join(".local/share/icons/hicolor/256x256/apps/org.curvebook.CurveBook.png"),
        home_space.join(".local/share/icons/hicolor/scalable/apps/org.curvebook.CurveBook.svg"),
        home_space.join(".local/share/doc/curvebook"),
        home_space.join(".local/share/mime/packages/org.curvebook.CurveBook.xml"),
        home_space.join(".local/share/metainfo/org.curvebook.CurveBook.metainfo.xml"),
    ] {
        assert!(!gone.exists(), "uninstall.sh left behind {}", gone.display());
    }
    assert!(user_prefs.is_file(), "uninstall.sh must never delete user preferences");

    // 2. Custom --prefix install/uninstall and fail-closed unknown flags.
    let custom_prefix = fx.path.join("opt-curvebook");
    let custom_in = Command::new("sh")
        .arg(archive_root.join("install.sh"))
        .args(["--prefix", custom_prefix.to_str().ok_or("utf8")?])
        .env("HOME", &home_space)
        .output()
        .map_err(|e| format!("install.sh --prefix: {e}"))?;
    assert!(custom_in.status.success(), "install.sh --prefix failed: {}", String::from_utf8_lossy(&custom_in.stderr));
    assert!(custom_prefix.join("bin/curvebook").is_file() && custom_prefix.join("share/applications/org.curvebook.CurveBook.desktop").is_file());
    let custom_out = Command::new("sh")
        .arg(custom_prefix.join("share/curvebook/uninstall.sh"))
        .args(["--prefix", custom_prefix.to_str().ok_or("utf8")?])
        .env("HOME", &home_space)
        .output()
        .map_err(|e| format!("uninstall.sh --prefix: {e}"))?;
    assert!(custom_out.status.success(), "uninstall.sh --prefix failed: {}", String::from_utf8_lossy(&custom_out.stderr));
    assert!(!custom_prefix.join("bin/curvebook").exists());

    let bad_flag = Command::new("sh").arg(archive_root.join("install.sh")).arg("--bogus").output().map_err(|e| format!("install.sh --bogus: {e}"))?;
    assert!(!bad_flag.status.success(), "unknown flag must fail closed");

    // HV-658: relative --prefix must be rejected before writing broken relative Exec=/TryExec= entries.
    let rel_prefix = Command::new("sh")
        .arg(archive_root.join("install.sh"))
        .args(["--prefix", "./local-cb"])
        .env("HOME", &home_space)
        .output()
        .map_err(|e| format!("install.sh relative --prefix: {e}"))?;
    assert!(!rel_prefix.status.success(), "relative --prefix must fail closed");
    assert!(
        String::from_utf8_lossy(&rel_prefix.stderr).contains("absolute path"),
        "expected absolute-path error, got: {}",
        String::from_utf8_lossy(&rel_prefix.stderr)
    );

    assert_linux_install_escapes_special_desktop_chars(&archive_root, &fx.path, &home_space)?;

    Ok(())
}

#[cfg(unix)]
fn assert_linux_install_escapes_special_desktop_chars(archive_root: &Path, fx_path: &Path, home_space: &Path) -> Result<(), String> {
    // Desktop Entry Spec v1.5 escaping for reserved characters ($, `, \, ", %, spaces) without awk -v mangling.
    let special_prefix = fx_path.join("my $lab `b` \\b \"q\" 100%");
    let special_in = Command::new("sh")
        .arg(archive_root.join("install.sh"))
        .args(["--prefix", special_prefix.to_str().ok_or("utf8")?])
        .env("HOME", home_space)
        .output()
        .map_err(|e| format!("install.sh special prefix: {e}"))?;
    assert!(
        special_in.status.success(),
        "install.sh special prefix failed:\n{}\n{}",
        String::from_utf8_lossy(&special_in.stdout),
        String::from_utf8_lossy(&special_in.stderr)
    );
    let special_desktop = special_prefix.join("share/applications/org.curvebook.CurveBook.desktop");
    let special_text = fs::read_to_string(&special_desktop).map_err(|e| e.to_string())?;
    assert!(
        special_text.contains(r#"my \\$lab \\`b\\` \\\\b \\"q\\" 100%%/bin/curvebook" -- %F"#),
        "expected Desktop Entry Spec v1.5 double-escaped Exec= in:\n{special_text}"
    );
    assert!(
        special_text.contains(r#"my $lab `b` \\b "q" 100%/bin/curvebook"#),
        "expected Desktop Entry string-escaped TryExec= without \\b mangling in:\n{special_text}"
    );
    assert!(!special_text.contains('\x08'), "awk must not interpret \\b in binary paths");
    let special_thumbnailer = special_prefix.join("share/thumbnailers/org.curvebook.CurveBook.thumbnailer");
    let special_thumb_text = fs::read_to_string(&special_thumbnailer).map_err(|e| e.to_string())?;
    assert!(
        special_thumb_text.contains(r#"my \\$lab \\`b\\` \\\\b \\"q\\" 100%%/bin/curvebook-cli" thumbnail --size %s %i %o"#),
        "expected Desktop Entry Spec v1.5 double-escaped thumbnailer Exec= in:\n{special_thumb_text}"
    );
    assert!(
        special_thumb_text.contains(r#"my $lab `b` \\b "q" 100%/bin/curvebook-cli"#),
        "expected string-escaped thumbnailer TryExec= without \\b mangling in:\n{special_thumb_text}"
    );
    assert!(!special_thumb_text.contains('\x08'), "awk must not interpret \\b in thumbnailer paths");
    if let Ok(val) = Command::new("desktop-file-validate").arg(&special_desktop).output() {
        assert!(
            val.status.success(),
            "desktop-file-validate rejected special-char desktop file:\n{}\n{}",
            String::from_utf8_lossy(&val.stdout),
            String::from_utf8_lossy(&val.stderr)
        );
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn hv051_clean_worktrees_preserves_detached_head_under_apply() -> Result<(), String> {
    let root = workspace_root()?;
    let fx = TempDirGuard::new("hv051-clean-worktrees")?;
    let repo = fx.path.join("repo");
    fs::create_dir_all(repo.join("scripts")).map_err(|e| e.to_string())?;
    fs::copy(root.join("scripts/clean-worktrees.sh"), repo.join("scripts/clean-worktrees.sh")).map_err(|e| e.to_string())?;

    let run_git = |args: &[&str]| -> Result<(), String> {
        let out = Command::new("git")
            .current_dir(&repo)
            .args(args)
            .env("GIT_AUTHOR_NAME", "Test")
            .env("GIT_AUTHOR_EMAIL", "test@example.com")
            .env("GIT_COMMITTER_NAME", "Test")
            .env("GIT_COMMITTER_EMAIL", "test@example.com")
            .output()
            .map_err(|e| format!("git {args:?}: {e}"))?;
        if !out.status.success() {
            return Err(format!("git {args:?} failed: {}", String::from_utf8_lossy(&out.stderr)));
        }
        Ok(())
    };
    run_git(&["init", "-b", "main"])?;
    fs::write(repo.join("README.md"), "init\n").map_err(|e| e.to_string())?;
    run_git(&["add", "README.md"])?;
    run_git(&["commit", "-m", "init"])?;

    let wt = repo.join(".cb-worktrees/detached-bisect");
    fs::create_dir_all(repo.join(".cb-worktrees")).map_err(|e| e.to_string())?;
    run_git(&["worktree", "add", "--detach", wt.to_str().ok_or("utf8")?, "HEAD"])?;

    let out = Command::new("bash")
        .current_dir(&repo)
        .arg(repo.join("scripts/clean-worktrees.sh"))
        .arg("--apply")
        .output()
        .map_err(|e| format!("run clean-worktrees.sh: {e}"))?;
    assert!(out.status.success(), "clean-worktrees.sh failed: {}", String::from_utf8_lossy(&out.stderr));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("[keep unmerged] detached-bisect (detached)"), "detached worktree must be kept:\n{stdout}");
    assert!(wt.is_dir(), "detached worktree must not be removed under --apply");
    Ok(())
}

#[cfg(unix)]
#[test]
fn hv348_hv349_hv351_env_validation_legal_docs_and_glibc_objdump_fail_closed() -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;

    let root = workspace_root()?;
    let fx = TempDirGuard::new("hv348-349-351")?;
    let fake_repo = fx.path.join("repo");
    fs::create_dir_all(fake_repo.join("packaging")).map_err(|e| e.to_string())?;
    fs::copy(root.join("packaging/env.sh"), fake_repo.join("packaging/env.sh")).map_err(|e| e.to_string())?;
    fs::write(fake_repo.join("Cargo.toml"), "[workspace.package]\nversion = \"0.2.0\"\n").map_err(|e| e.to_string())?;

    // HV-349: invalid CURVEBOOK_VERSION or CURVEBOOK_BUILD_DATE fails closed in env.sh.
    let bad_ver = Command::new("bash")
        .args(["-c", ". \"$1\""])
        .arg("--")
        .arg(fake_repo.join("packaging/env.sh"))
        .env("CURVEBOOK_VERSION", "0.2.0/evil&xml")
        .output()
        .map_err(|e| e.to_string())?;
    assert!(!bad_ver.status.success() && String::from_utf8_lossy(&bad_ver.stderr).contains("invalid VERSION"));

    let bad_date = Command::new("bash")
        .args(["-c", ". \"$1\""])
        .arg("--")
        .arg(fake_repo.join("packaging/env.sh"))
        .env("CURVEBOOK_BUILD_DATE", "2026-12-20/bad")
        .output()
        .map_err(|e| e.to_string())?;
    assert!(!bad_date.status.success() && String::from_utf8_lossy(&bad_date.stderr).contains("invalid CURVEBOOK_BUILD_DATE"));

    // HV-348: copy_docs fails closed when required legal/attribution docs or THIRD-PARTY-LICENSES.html are missing.
    let dest = fx.path.join("docs-dest");
    fs::create_dir_all(&dest).map_err(|e| e.to_string())?;
    let missing_doc = Command::new("bash")
        .args(["-c", ". \"$1\" && copy_docs \"$2\""])
        .arg("--")
        .arg(fake_repo.join("packaging/env.sh"))
        .arg(&dest)
        .output()
        .map_err(|e| e.to_string())?;
    assert!(!missing_doc.status.success() && String::from_utf8_lossy(&missing_doc.stderr).contains("missing required legal/attribution document"));

    for f in ["LICENSE-MIT", "LICENSE-APACHE", "NOTICE", "ATTRIBUTION.md", "ASSETS.md"] {
        fs::write(fake_repo.join(f), "ok\n").map_err(|e| e.to_string())?;
    }
    let missing_html = Command::new("bash")
        .args(["-c", ". \"$1\" && copy_docs \"$2\""])
        .arg("--")
        .arg(fake_repo.join("packaging/env.sh"))
        .arg(&dest)
        .output()
        .map_err(|e| e.to_string())?;
    assert!(!missing_html.status.success() && String::from_utf8_lossy(&missing_html.stderr).contains("THIRD-PARTY-LICENSES.html"));

    fs::create_dir_all(fake_repo.join("licenses")).map_err(|e| e.to_string())?;
    fs::write(fake_repo.join("licenses/THIRD-PARTY-LICENSES.html"), "<html>ok</html>\n").map_err(|e| e.to_string())?;
    let ok_docs = Command::new("bash")
        .args(["-c", ". \"$1\" && copy_docs \"$2\""])
        .arg("--")
        .arg(fake_repo.join("packaging/env.sh"))
        .arg(&dest)
        .output()
        .map_err(|e| e.to_string())?;
    assert!(ok_docs.status.success(), "copy_docs with all required docs failed: {}", String::from_utf8_lossy(&ok_docs.stderr));

    // HV-351: smoke-test.sh --check-glibc fails closed when objdump -T fails.
    let fake_bin = fx.path.join("mock-bin");
    fs::create_dir_all(&fake_bin).map_err(|e| e.to_string())?;
    let bad_objdump = fake_bin.join("objdump");
    fs::write(&bad_objdump, "#!/bin/sh\necho 'corrupt elf' >&2\nexit 1\n").map_err(|e| e.to_string())?;
    fs::set_permissions(&bad_objdump, fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
    let tgz_dir = fx.path.join("smoke-dist");
    let pkg_root = fx.path.join("pkg-src/curvebook-0.2.0-linux-x86_64");
    fs::create_dir_all(pkg_root.join("bin")).map_err(|e| e.to_string())?;
    fs::create_dir_all(&tgz_dir).map_err(|e| e.to_string())?;
    for b in ["curvebook", "curvebook-cli"] {
        let p = pkg_root.join("bin").join(b);
        fs::write(&p, "#!/bin/sh\necho 'CurveBook 0.2.0'\n").map_err(|e| e.to_string())?;
        fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
    }
    for s in ["install.sh", "uninstall.sh"] {
        let p = pkg_root.join(s);
        fs::write(&p, "#!/bin/sh\nexit 0\n").map_err(|e| e.to_string())?;
        fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
    }
    let tar_out = Command::new("tar")
        .args(["-C", fx.path.join("pkg-src").to_str().ok_or("utf8")?, "-czf"])
        .arg(tgz_dir.join("curvebook-0.2.0-linux-x86_64.tar.gz"))
        .arg("curvebook-0.2.0-linux-x86_64")
        .output()
        .map_err(|e| e.to_string())?;
    assert!(tar_out.status.success());
    let orig_path = std::env::var("PATH").unwrap_or_default();
    let smoke_fail = Command::new("bash")
        .arg(root.join("packaging/linux/smoke-test.sh"))
        .args(["--skip-headless", "--check-glibc"])
        .arg(&tgz_dir)
        .env("PATH", format!("{}:{orig_path}", fake_bin.display()))
        .output()
        .map_err(|e| e.to_string())?;
    assert!(
        !smoke_fail.status.success() && String::from_utf8_lossy(&smoke_fail.stderr).contains("objdump -T failed"),
        "smoke-test.sh must fail closed when objdump -T fails: stdout={} stderr={}",
        String::from_utf8_lossy(&smoke_fail.stdout),
        String::from_utf8_lossy(&smoke_fail.stderr)
    );
    Ok(())
}
