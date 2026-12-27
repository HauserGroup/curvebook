use super::*;
#[cfg(unix)]
use crate::scan_util::test_support::{TestDir, zip_bytes};
use curvebook_platform::sha256::sha256_hex;
use std::path::{Path, PathBuf};

fn build_squashfs_v4_superblock(block_size: u32, block_log: u16, comp_id: u16) -> [u8; 96] {
    let mut sb = [0u8; 96];
    sb[..4].copy_from_slice(b"hsqs");
    sb[12..16].copy_from_slice(&block_size.to_le_bytes());
    sb[20..22].copy_from_slice(&comp_id.to_le_bytes());
    sb[22..24].copy_from_slice(&block_log.to_le_bytes());
    sb[28..30].copy_from_slice(&4u16.to_le_bytes());
    sb
}

#[cfg(unix)]
fn write_exec_script(dir: &TestDir, rel: &str, body: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.write(rel, body);
    let mut perms = std::fs::metadata(&path).unwrap().permissions();
    perms.set_mode(0o755);
    std::fs::set_permissions(&path, perms).unwrap();
    path
}

#[cfg(unix)]
fn write_checksums(dir: &Path) {
    let names: Vec<String> = crate::scan_util::read_dir_paths_sorted(dir)
        .unwrap()
        .into_iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .filter(|n| n != CHECKSUMS_FILE)
        .collect();
    let body: String = names.iter().map(|n| format!("{}  {n}\n", sha256_hex(&std::fs::read(dir.join(n)).unwrap()))).collect();
    std::fs::write(dir.join(CHECKSUMS_FILE), body).unwrap();
}

#[cfg(unix)]
fn build_minimal_clean_tar_gz(entry_path: &str, data: &[u8]) -> Vec<u8> {
    let (mut tar, mut hdr) = (Vec::new(), [0u8; 512]);
    hdr[..entry_path.len()].copy_from_slice(entry_path.as_bytes());
    for (range, val) in
        [(100..108, &b"0000644\0"[..]), (108..116, b"0000000\0"), (116..124, b"0000000\0"), (136..148, b"00000000000\0"), (257..265, b"ustar\x0000")]
    {
        hdr[range].copy_from_slice(val);
    }
    hdr[124..136].copy_from_slice(format!("{:011o}\0", data.len()).as_bytes());
    hdr[148..156].fill(b' ');
    hdr[156] = b'0';
    let chksum: u32 = hdr.iter().map(|&b| u32::from(b)).sum();
    hdr[148..156].copy_from_slice(format!("{chksum:06o}\0 ").as_bytes());
    tar.extend_from_slice(&hdr);
    tar.extend_from_slice(data);
    tar.resize(tar.len() + ((512 - (data.len() % 512)) % 512) + 1024, 0);
    let (mut gz, len) = (vec![0x1f, 0x8b, 0x08, 0, 0, 0, 0, 0, 0, 3, 1], tar.len() as u16);
    for chunk in [&len.to_le_bytes()[..], &(!len).to_le_bytes(), &tar, &crc32fast::hash(&tar).to_le_bytes(), &(tar.len() as u32).to_le_bytes()] {
        gz.extend_from_slice(chunk);
    }
    gz
}

#[test]
fn cli_paths_sha256_squashfs_formats_sbom_and_listing_guards() {
    assert_eq!(
        (sha256_hex(b""), sha256_hex(b"abc")),
        (
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855".into(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".into()
        )
    );
    let mut img = vec![0x7f, b'E', b'L', b'F'];
    img.resize(256, 0);
    img.extend_from_slice(b"hsqs_decoy_invalid_superblock___________________________________");
    img.resize(4096, 0);
    let off = img.len();
    img.extend_from_slice(&build_squashfs_v4_superblock(131_072, 17, 1));
    assert_eq!((find_squashfs_offset(&img), find_squashfs_offset(b"plain")), (Some(off), None));

    let beta = parse_args(&["--expect-beta-set", "v0.1.0-beta.1", "--cross-os-reports", "dist/r", "dist/rel"].map(String::from)).unwrap();
    assert_eq!((beta.expect_beta_set.as_deref(), beta.checksum_mode), (Some("0.1.0-beta.1"), ChecksumMode::Required));
    for bad in [
        &[][..],
        &["--require-checksums", "--no-checksums", "d"],
        &["--expect-beta-set", "0.1.0", "--no-checksums", "d"],
        &["--expect-beta-set", "../evil", "d"],
        &["--unknown", "d"],
        &["--report"],
        &["--report", "--no-checksums", "d"],
        &["--report", "", "d"],
        &["--cross-os-reports", "--report", "out.json", "d"],
        &["--cross-os-reports", " ", "d"],
        &["a", "b"],
    ] {
        assert!(parse_args(&bad.iter().map(|&s| s.to_owned()).collect::<Vec<_>>()).is_err());
    }
    for r in ["a.deb", "a.rpm", "a.flatpak", "a.AppImage.zsync", "a.exe"] {
        assert!(classify_asset_name(r).is_err(), "{r}");
    }
    for m in ["../escape.txt", "/etc/passwd", "C:\\win.ini", "dir\\file.txt"] {
        assert!(validate_safe_archive_member_path("p.tar.gz", m).is_err());
    }
    assert_eq!(validate_safe_archive_member_path("p.tar.gz", "./usr/bin/curvebook").unwrap(), PathBuf::from("usr/bin/curvebook"));
    let h64 = "a".repeat(64);
    assert_eq!(parse_sha256sums(&format!("{h64}  a.zip\n")).unwrap().len(), 1);
    for bad in ["", "bad  a.zip\n", &format!("{h64}  ../x.zip\n"), &format!("{h64}  SHA256SUMS.txt\n")] {
        assert!(parse_sha256sums(bad).is_err());
    }
    assert_eq!(validate_verbose_archive_listing("ok.tar.gz", "drwxr-xr-x 0 u g 0 Nov 23 04:50 ./usr/\n-rw-r--r-- 0 u g 12 Nov 23 04:50 ./usr/Read Me.txt\n-rw-r--r-- 0/0 45 2026-11-23 04:50 usr/bin/cb\n").unwrap(), 2);
    for bad in [
        "lrwxr-xr-x 0 0 0 0 Nov 23 04:50 sym -> /etc/passwd",
        "hrw-r--r-- 0 0 0 0 Nov 23 04:50 hard link to /etc/passwd",
        "-rw-r--r-- 0 0 0 7 Nov 23 04:50 ../escape.txt",
        "-rw-r--r-- 0 2026-01-01 00:00 safe 6 Jan 1 1970 /abs/escaped.txt",
        "-rw-r--r-- 0/0 600000000 2026-11-23 04:50 usr/bin/huge",
        "-rw-r--r-- 0 0 0 10 Nov 23 04:50 doc/A.txt\n-rw-r--r-- 0 0 0 10 Nov 23 04:50 doc/a.txt",
    ] {
        assert!(validate_verbose_archive_listing("bad.tar.gz", bad).is_err(), "{bad}");
    }
    assert!(checked_sum_usize([usize::MAX, 1].into_iter(), "x").is_err() && absolute_tool_path(Path::new("")).is_err());
    assert_eq!(
        (strip_windows_verbatim_prefix(Path::new(r"\\?\C:\a.msi")), strip_windows_verbatim_prefix(Path::new(r"\\?\UNC\s\sh\a.msi"))),
        (PathBuf::from(r"C:\a.msi"), PathBuf::from(r"\\s\sh\a.msi"))
    );

    let sbom = |fmt: &str, name: &str, ver: &str, cli_n: &str, cli_v: &str| {
        format!(
            r#"{{"bomFormat":"{fmt}","specVersion":"1.5","serialNumber":"urn:uuid:01234567-89ab-5cde-8f01-23456789abcd","metadata":{{"component":{{"name":"{name}","version":"{ver}"}}}},"components":[{{"name":"{cli_n}","version":"{cli_v}"}}]}}"#
        )
    };
    assert!(
        validate_cyclonedx_sbom_json("curvebook-0.1.0.cdx.json", &sbom("CycloneDX", "curvebook", "0.1.0", "curvebook-cli", "0.1.0"), Some("0.1.0"))
            .is_ok()
    );
    for (payload, ev, needle) in [
        ("not-json".into(), Some("0.1.0"), "invalid CycloneDX JSON"),
        ("[]".into(), Some("0.1.0"), "must be a JSON object"),
        (sbom("SPDX", "curvebook", "0.1.0", "curvebook-cli", "0.1.0"), Some("0.1.0"), "bomFormat"),
        (r#"{"bomFormat":"CycloneDX","components":[{"name":"serde"}]}"#.into(), Some("0.1.0"), "specVersion"),
        (r#"{"bomFormat":"CycloneDX","specVersion":"1.5","components":[{"name":"serde"}]}"#.into(), Some("0.1.0"), "serialNumber"),
        (r#"{"bomFormat":"CycloneDX","specVersion":"1.5","serialNumber":"not-a-uuid","components":[{"name":"serde"}]}"#.into(), Some("0.1.0"), "serialNumber"),
        (r#"{"bomFormat":"CycloneDX","specVersion":"1.5","serialNumber":"urn:uuid:01234567-89ab-5cde-8f01-23456789abcd","components":[]}"#.into(), Some("0.1.0"), "empty `components`"),
        (r#"{"bomFormat":"CycloneDX","specVersion":"1.5","serialNumber":"urn:uuid:01234567-89ab-5cde-8f01-23456789abcd","components":[{"name":"curvebook-cli"}]}"#.into(), Some("0.1.0"), "metadata.component"),
        (sbom("CycloneDX", "other", "0.1.0", "curvebook-cli", "0.1.0"), Some("0.1.0"), "metadata.component.name"),
        (sbom("CycloneDX", "curvebook", "bad", "curvebook-cli", "bad"), None, "not valid SemVer"),
        (sbom("CycloneDX", "curvebook", "0.2.0", "curvebook-cli", "0.2.0"), None, "SBOM filename version"),
        (sbom("CycloneDX", "curvebook", "0.1.0", "curvebook-cli", "0.1.0"), Some("0.9.0"), "expected version"),
        (sbom("CycloneDX", "curvebook", "0.1.0", "serde", "0.1.0"), Some("0.1.0"), "curvebook-cli"),
        (sbom("CycloneDX", "curvebook", "0.1.0", "curvebook-cli", "0.2.0"), Some("0.1.0"), "curvebook-cli"),
    ] {
        assert!(validate_cyclonedx_sbom_json("curvebook-0.1.0.cdx.json", &payload, ev).unwrap_err().contains(needle), "{needle}");
    }
}

#[cfg(unix)]
#[test]
fn tool_dispatch_and_expect_beta_set_verify_containers_detach_dmg_and_cross_os_reports() {
    let (root, dir) = (crate::workspace_root().unwrap(), TestDir::new("relscan-dispatch"));
    let (detach_log, planted) = (dir.join("hdiutil-detach.log"), concat!("Ori", "gin", "Pro"));
    let unsquashfs = write_exec_script(
        &dir,
        "mock-bin/unsquashfs",
        &format!(
            "#!/bin/sh\nset -eu\nlist=0; off=\"\"; dest=\"\"; src=\"\"\nwhile [ $# -gt 0 ]; do case \"$1\" in -ll) list=1; shift ;; -no-progress) shift ;; -o) off=\"$2\"; shift 2 ;; -d) dest=\"$2\"; shift 2 ;; *) src=\"$1\"; shift ;; esac; done\n[ \"$off\" = \"512\" ] || exit 2\nif [ \"$list\" = \"1\" ]; then\n  printf '%s\\n' 'Parallel unsquashfs: Using 1 processor'\n  printf '%s\\n' '2 inodes (1 blocks) to write'\n  printf '\\n'\n  printf '%s\\n' 'drwxr-xr-x root/root 0 2026-12-20 00:00 squashfs-root'\n  printf '%s\\n' '-rw-r--r-- root/root 16 2026-12-20 00:00 squashfs-root/usr/share/doc/curvebook/README.txt'\n  exit 0\nfi\nmkdir -p \"$dest/usr/share/doc/curvebook\"\ncase \"$src\" in *dirty*) printf '{planted}\\n' > \"$dest/usr/share/doc/curvebook/README.txt\" ;; *) printf 'CurveBook clean\\n' > \"$dest/usr/share/doc/curvebook/README.txt\" ;; esac\n"
        ),
    );
    let hdiutil = write_exec_script(
        &dir,
        "mock-bin/hdiutil",
        &format!(
            "#!/bin/sh\nset -eu\ncase \"$1\" in attach) mkdir -p \"$6/CurveBook.app/Contents/Resources\"; ln -s /Applications \"$6/Applications\"; cp \"$7\" \"$6/CurveBook.app/Contents/Resources/README.txt\" ;; detach) printf 'detached\\n' >> \"{}\" ;; *) exit 2 ;; esac\n",
            detach_log.display()
        ),
    );
    let msiexec = write_exec_script(
        &dir,
        "mock-bin/msiexec",
        "#!/bin/sh\nset -eu\n[ \"$1\" = \"/a\" ] && [ \"$3\" = \"/qn\" ]\ntarget=\"${4#TARGETDIR=}\"\ncp \"$2\" \"$target/$(basename \"$2\")\"\nmkdir -p \"$target/PFiles/CurveBook\"\ncp \"$2\" \"$target/PFiles/CurveBook/README.txt\"\n",
    );
    let tools = ToolConfig {
        unsquashfs_bin: unsquashfs.to_string_lossy().into_owned(),
        hdiutil_bin: hdiutil.to_string_lossy().into_owned(),
        msiexec_bin: msiexec.to_string_lossy().into_owned(),
        allow_dmg: true,
        allow_msi: true,
        ..ToolConfig::default()
    };
    let mut app_bytes = vec![0x7f, b'E', b'L', b'F'];
    app_bytes.resize(512, 0);
    app_bytes.extend_from_slice(&build_squashfs_v4_superblock(131_072, 17, 1));
    let mk_opts = |assets_dir: PathBuf| ScanOptions {
        assets_dir,
        checksum_mode: ChecksumMode::Required,
        report_path: None,
        expect_beta_set: None,
        cross_os_reports_dir: None,
    };

    dir.write_bytes("clean/cb.AppImage", &app_bytes);
    dir.write("clean/cb.dmg", "CurveBook DMG\n");
    dir.write("clean/cb.msi", "CurveBook MSI\n");
    write_checksums(&dir.join("clean"));
    assert_eq!(
        (
            scan_release_dir_with_tools(&root, &mk_opts(dir.join("clean")), &tools).unwrap().asset_count,
            std::fs::read_to_string(&detach_log).unwrap().lines().count()
        ),
        (4, 1)
    );

    dir.write_bytes("dirty/cb-dirty.AppImage", &app_bytes);
    dir.write("dirty/cb-dirty.dmg", &format!("{planted}\n"));
    dir.write("dirty/cb-dirty.msi", &format!("{planted}\n"));
    write_checksums(&dir.join("dirty"));
    let err = scan_release_dir_with_tools(&root, &mk_opts(dir.join("dirty")), &tools).unwrap_err();
    assert!(
        err.contains("cb-dirty.AppImage!")
            && err.contains("cb-dirty.dmg!")
            && err.contains("cb-dirty.msi!")
            && std::fs::read_to_string(&detach_log).unwrap().lines().count() == 2
    );

    let (ver, dmg_b, x64_b, arm_b) = ("0.1.0-beta.1", b"DMG\n", b"MSIx64\n", b"MSIarm\n");
    let tgz = build_minimal_clean_tar_gz("cb/README.txt", b"CurveBook FreeBSD\n");
    let mk_mcpb = |bin: &str| {
        let manifest = serde_json::to_vec(&serde_json::json!({
            "manifest_version": "0.4",
            "name": "curvebook",
            "version": ver,
            "server": { "type": "binary", "entry_point": format!("server/{bin}") }
        }))
        .unwrap();
        let entry = format!("server/{bin}");
        zip_bytes(&[("manifest.json", &manifest), (&entry, b"CurveBook CLI\n")])
    };
    let (mcpb_unix, mcpb_win) = (mk_mcpb("curvebook-cli"), mk_mcpb("curvebook-cli.exe"));
    let sbom = serde_json::to_vec(&serde_json::json!({"bomFormat":"CycloneDX","specVersion":"1.5","serialNumber":"urn:uuid:01234567-89ab-5cde-8f01-23456789abcd","metadata":{"component":{"name":"curvebook","version":ver}},"components":[{"name":"curvebook-cli","version":ver},{"name":"serde","version":"1.0.219"}]})).unwrap();
    let (dmg_n, x64_n, arm_n) =
        (format!("curvebook-{ver}-macos-universal.dmg"), format!("curvebook-{ver}-windows-x64.msi"), format!("curvebook-{ver}-windows-arm64.msi"));
    for (name, bytes) in [
        (dmg_n.as_str(), &dmg_b[..]),
        (&format!("curvebook-{ver}-macos-universal.mcpb"), &mcpb_unix[..]),
        (x64_n.as_str(), &x64_b[..]),
        (&format!("curvebook-{ver}-windows-x64.mcpb"), &mcpb_win[..]),
        (arm_n.as_str(), &arm_b[..]),
        (&format!("curvebook-{ver}-windows-arm64.mcpb"), &mcpb_win[..]),
        (&format!("curvebook-{ver}-linux-x86_64.tar.gz"), &tgz[..]),
        (&format!("curvebook-{ver}-linux-x86_64.mcpb"), &mcpb_unix[..]),
        (&format!("curvebook-{ver}-linux-aarch64.tar.gz"), &tgz[..]),
        (&format!("curvebook-{ver}-linux-aarch64.mcpb"), &mcpb_unix[..]),
        (&format!("curvebook-{ver}-freebsd-x86_64.tar.gz"), &tgz[..]),
        (&format!("curvebook-{ver}.cdx.json"), &sbom[..]),
        (LICENSES_HTML_FILE, b"<html><title>CurveBook</title></html>\n"),
    ] {
        dir.write_bytes(&format!("beta/{name}"), bytes);
    }
    write_checksums(&dir.join("beta"));
    let mk_rep = |host: &str, items: &[(&str, &str, &[u8])]| {
        let a: Vec<_> = items
            .iter()
            .map(|&(n, k, b)| serde_json::json!({"name":n,"kind":k,"size_bytes":b.len(),"sha256":sha256_hex(b),"unpacked_files":4}))
            .collect();
        serde_json::to_vec(&serde_json::json!({"ok":true,"host_os":host,"assets":a})).unwrap()
    };
    dir.write_bytes("reports/mac.json", &mk_rep("macos", &[(&dmg_n, "dmg", dmg_b)]));
    dir.write_bytes("reports/win.json", &mk_rep("windows", &[(&x64_n, "msi", x64_b), (&arm_n, "msi", arm_b)]));
    let linux_tools =
        ToolConfig { unsquashfs_bin: unsquashfs.to_string_lossy().into_owned(), allow_dmg: false, allow_msi: false, ..ToolConfig::default() };
    let opts = ScanOptions {
        assets_dir: dir.join("beta"),
        checksum_mode: ChecksumMode::Required,
        report_path: None,
        expect_beta_set: Some(ver.to_owned()),
        cross_os_reports_dir: Some(dir.join("reports")),
    };
    assert_eq!(scan_release_dir_with_tools(&root, &opts, &linux_tools).unwrap().asset_count, 14);
    assert!(scan_release_dir_with_tools(&root, &ScanOptions { cross_os_reports_dir: None, ..opts.clone() }, &linux_tools).is_err());
    dir.write_bytes("reports/mac.json", &mk_rep("linux", &[(&dmg_n, "dmg", dmg_b)]));
    assert!(scan_release_dir_with_tools(&root, &opts, &linux_tools).unwrap_err().contains("host_os=macos"));
    assert!(!super::is_valid_cyclonedx_serial_number("urn:uuid:01234567-89AB-5CDE-8F01-23456789ABCD"));
    assert!(super::is_valid_cyclonedx_serial_number("urn:uuid:01234567-89ab-5cde-8f01-23456789abcd"));

    // CB-339: single-pass combined dist scanner catches nested ZIP brand/cleanroom/asset hits and corrupt extra-ext archives (.docx).
    // CB-622: staged `.md` files (e.g. `agents.md`, `skill.md`) are also scanned for secrets when `scan_secrets_text` is enabled.
    let (combo, notice) = (TestDir::new("relscan-combined"), format!("Copyright 2025 {planted}\n"));
    combo.write_bytes("nested.zip", &zip_bytes(&[("note.txt", notice.as_bytes()), ("pic.png", b"\x89PNG\r\n\x1a\n")]));
    combo.write_bytes("bad.docx", b"NOT_A_ZIP");
    let planted_token = format!("{}{}", "ghp_", "0123456789abcdef0123456789abcdef0123");
    combo.write("agents.md", &format!("# Agents\n\nToken: {planted_token}\n"));
    let cfg = CombinedDistConfig { run_brands: true, run_cleanroom: true, strict_dist_brands: true, scan_secrets_text: true, ..Default::default() };
    let cat = crate::assets::load_repo_asset_catalog(&root).unwrap();
    let res = scan_dist_tree_combined(Some(&cat), combo.path(), &cfg, |_| true).unwrap();
    assert_eq!((res.stats.files, res.stats.archive_entries), (3, 2));

    // AppImage ELF runtime stub is scanned for brands (not only cleanroom).
    let mut branded_stub_app = vec![0x7f, b'E', b'L', b'F'];
    branded_stub_app.extend_from_slice(planted.as_bytes());
    branded_stub_app.resize(512, 0);
    branded_stub_app.extend_from_slice(&build_squashfs_v4_superblock(131_072, 17, 1));
    dir.write_bytes("stub-brand/cb-stub.AppImage", &branded_stub_app);
    write_checksums(&dir.join("stub-brand"));
    let stub_err = scan_release_dir_with_tools(&root, &mk_opts(dir.join("stub-brand")), &tools).unwrap_err();
    assert!(stub_err.contains("cb-stub.AppImage#runtime") && stub_err.contains("[brands]"), "expected runtime stub brand hit: {stub_err}");

    // SquashFS pre-listing enforces per-entry size and entry-count caps before extraction.
    let bomb_unsquashfs = write_exec_script(
        &dir,
        "mock-bin/unsquashfs-bomb",
        "#!/bin/sh\nset -eu\nif [ \"$1\" = \"-ll\" ]; then\n  printf '%s\\n' 'Parallel unsquashfs: Using 1 processor' '1 inodes (1 blocks) to write' '-rw-r--r-- root/root 999999999999 2026-12-20 00:00 squashfs-root/huge.bin'\n  exit 0\nfi\nexit 99\n",
    );
    let bomb_tools = ToolConfig { unsquashfs_bin: bomb_unsquashfs.to_string_lossy().into_owned(), ..tools };
    dir.write_bytes("bomb/cb-bomb.AppImage", &app_bytes);
    write_checksums(&dir.join("bomb"));
    let bomb_err = scan_release_dir_with_tools(&root, &mk_opts(dir.join("bomb")), &bomb_tools).unwrap_err();
    assert!(bomb_err.contains("exceeds per-entry cap"), "expected SquashFS pre-listing cap rejection: {bomb_err}");
    assert!(res.brand_hits.iter().any(|h| h.path == "nested.zip!note.txt" && h.brand == planted.to_ascii_lowercase()));
    assert!(res.cleanroom_hits.iter().any(|h| h.path == "nested.zip!note.txt"));
    assert!(res.asset_violations.iter().any(|v| v.contains("nested.zip!pic.png")));
    assert!(res.asset_violations.iter().any(|v| v.contains("bad.docx")));
    assert!(res.secret_hits.iter().any(|h| h.location == "agents.md"), "expected secret hit in agents.md: {:?}", res.secret_hits);
}
