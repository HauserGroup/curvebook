use super::{
    check_non_loopback_host_or_ip, collect_rust_fn_spans, contains_browser_fetch_call, is_banned_crate_name, is_binary_web_asset_blob,
    is_socket_ip_array_ctx, mask_spans_preserving_lines, slice_has_loopback_guard,
};
use crate::scan_util::test_support::TestDir;

#[test]
fn network_primitive_scan_covers_tools_workspace_crates() {
    let dir = TestDir::new("telemetry-tools-scan");
    let net = "use std::net::TcpStream;\npub fn f() { let _ = TcpStream::connect(\"example.com:80\"); }\n";
    dir.write("tools/demo/src/lib.rs", net);
    // CB-1133: a source module named `dist` must be scanned like any other.
    dir.write("crates/math/src/dist/net.rs", net);
    let mut violations = Vec::new();
    let scanned = super::check_rust_network_primitives(dir.path(), &mut violations).unwrap();
    assert_eq!(scanned, 2);
    for path in ["tools/demo/src/lib.rs", "crates/math/src/dist/net.rs"] {
        assert!(violations.iter().any(|v| v.path == path), "{path} using std::net must trigger telemetry violation: {violations:?}");
    }
}

#[test]
fn socket_ip_array_ctx_distinguishes_socket_and_plain_arrays() {
    for (expr, arr) in [
        ("([10,0,0,1], 443)", "[10,0,0,1]"),
        ("(([10,0,0,1]), 443)", "[10,0,0,1]"),
        ("IpAddr::from([10,0,0,1])", "[10,0,0,1]"),
        ("Ipv4Addr::from(([10,0,0,1]))", "[10,0,0,1]"),
        ("Ipv6Addr::from([0;16])", "[0;16]"),
    ] {
        let left = expr.find(arr).unwrap();
        let right = left + arr.len();
        assert!(is_socket_ip_array_ctx(expr, left, right), "expected socket ctx for `{expr}`");
    }
    for (expr, arr) in [("let rgba = [10,0,0,1];", "[10,0,0,1]"), ("foo([10,0,0,1])", "[10,0,0,1]"), ("bar(([10,0,0,1]))", "[10,0,0,1]")] {
        let left = expr.find(arr).unwrap();
        let right = left + arr.len();
        assert!(!is_socket_ip_array_ctx(expr, left, right), "expected non-socket ctx for `{expr}`");
    }
}

#[test]
fn collect_rust_fn_spans_and_mask_spans_preserve_lines() {
    let prod = "const A: &str =    ;\nfn alpha() {\n    let s =    ;\n}\nfn decl();\nfn beta(v: u8) -> u8 {\n    v + 1\n}\n";
    let lits = "const A: &str = \"x\";\nfn alpha() {\n    let s = \"a\";\n}\nfn decl();\nfn beta(v: u8) -> u8 {\n    v + 1\n}\n";
    let spans = collect_rust_fn_spans(prod);
    assert_eq!(spans.len(), 2, "spans: {spans:?}");
    assert_eq!(spans[0].2, 2);
    assert_eq!(spans[1].2, 6);
    assert_eq!(prod.get(spans[0].0..spans[0].1), Some("fn alpha() {\n    let s =    ;\n}"));
    assert_eq!(prod.get(spans[1].0..spans[1].1), Some("fn beta(v: u8) -> u8 {\n    v + 1\n}"));

    let (masked_prod, masked_lits) = mask_spans_preserving_lines(prod, lits, &spans);
    assert_eq!(masked_prod.lines().count(), prod.lines().count());
    assert_eq!(masked_lits.lines().count(), lits.lines().count());
    assert!(masked_prod.starts_with("const A: &str =    ;\n"));
    assert!(masked_lits.starts_with("const A: &str = \"x\";\n"));
    assert!(masked_prod.contains("fn decl();"));
    assert!(!masked_prod.contains("alpha") && !masked_prod.contains("beta"));
    assert!(!masked_lits.contains("\"a\"") && masked_lits.contains("fn decl();"));
}

#[test]
fn slice_has_loopback_guard_accepts_guards_and_rejects_unbounded_sockets() {
    assert!(slice_has_loopback_guard("if addr.is_loopback() { bind(); }", ""));
    assert!(slice_has_loopback_guard("SocketAddr::from(([127, 0, 0, 1], port))", ""));
    assert!(slice_has_loopback_guard("TcpListener::bind((Ipv4Addr::LOCALHOST, 0))", ""));
    assert!(slice_has_loopback_guard("TcpListener::bind(\"\")", "TcpListener::bind(\"127.0.0.1:0\")"));
    assert!(slice_has_loopback_guard("TcpStream::connect(\"\")", "TcpStream::connect(\"[::1]:8080\")"));

    assert!(!slice_has_loopback_guard("TcpStream::connect(\"\")", "TcpStream::connect(\"198.51.100.1:443\")"));
    assert!(!slice_has_loopback_guard("let msg = \"\";", "let msg = \"127.0.0.1:8080\";"));
    assert!(!slice_has_loopback_guard("", ""));
}

#[test]
fn is_binary_web_asset_blob_checks_extensions_and_magic() {
    assert!(is_binary_web_asset_blob("packaging/icon.png", b"plain"));
    assert!(is_binary_web_asset_blob("packaging/font.WOFF2", b"plain"));
    assert!(is_binary_web_asset_blob("packaging/manual.pdf", b"plain"));
    assert!(is_binary_web_asset_blob("packaging/blob.dat", b"\x89PNG\r\n\x1a\nrest"));
    assert!(is_binary_web_asset_blob("packaging/blob.bin", b"PK\x03\x04rest"));

    assert!(!is_binary_web_asset_blob("packaging/install.sh", b"#!/bin/sh\necho ok\n"));
    assert!(!is_binary_web_asset_blob("packaging/index.html", b"<!doctype html><html></html>"));
}

#[test]
fn contains_browser_fetch_call_matches_globals_and_ignores_methods() {
    for hit in ["fetch('/api')", "  fetch (url)", "await window.fetch(url)", "globalthis.fetch(url)", "self.fetch(url)"] {
        assert!(contains_browser_fetch_call(hit), "expected fetch hit for `{hit}`");
    }
    for miss in ["prefetch('/api')", "client.fetch(url)", "mywindow.fetch(url)", "fetch_data(url)", "const fetch = 1;"] {
        assert!(!contains_browser_fetch_call(miss), "unexpected fetch hit for `{miss}`");
    }
}

#[test]
fn bans_http_ws_quic_families_and_single_label_non_loopback_hosts() {
    for banned in [
        "hyper",
        "hyper-util",
        "hyper-rustls",
        "reqwest-middleware",
        "ureq-proto",
        "curl-sys",
        "socket2-ext",
        "h2",
        "h3",
        "h3-quinn",
        "quinn",
        "quinn-proto",
        "tungstenite",
        "tokio-tungstenite",
    ] {
        assert!(is_banned_crate_name(banned), "expected `{banned}` to be banned");
    }
    for allowed in ["hyperbolic", "h264", "quinnic", "curling", "serde"] {
        assert!(!is_banned_crate_name(allowed), "unexpected ban on `{allowed}`");
    }
    for bad_host in ["metadata:80", "collector:8080", "internal-svc:443", "example.com:443"] {
        assert_eq!(check_non_loopback_host_or_ip(bad_host).as_deref(), Some(bad_host), "expected non-loopback hit for `{bad_host}`");
    }
    for ok_host in ["localhost:8080", "LOCALHOST:443", "127.0.0.1:8080", "[::1]:8080", "127.0.0.1", "::1"] {
        assert_eq!(check_non_loopback_host_or_ip(ok_host), None, "unexpected hit for loopback `{ok_host}`");
    }
}

#[cfg(unix)]
fn git_in(dir: &std::path::Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .current_dir(dir)
        .args(args)
        .env("GIT_AUTHOR_NAME", "CurveBook Test")
        .env("GIT_AUTHOR_EMAIL", "test@curvebook.invalid")
        .env("GIT_COMMITTER_NAME", "CurveBook Test")
        .env("GIT_COMMITTER_EMAIL", "test@curvebook.invalid")
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?} failed: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

#[cfg(unix)]
fn run_bash_gate(dir: &std::path::Path, script: &std::path::Path, clear: &[&str], envs: &[(&str, &str)]) -> std::process::Output {
    let mut cmd = std::process::Command::new("bash");
    cmd.arg(script).current_dir(dir);
    for &k in clear {
        cmd.env_remove(k);
    }
    for &(k, v) in envs {
        cmd.env(k, v);
    }
    cmd.output().unwrap()
}

#[cfg(unix)]
#[test]
fn release_ref_gate_rejects_unapproved_branch_and_off_main_tag() {
    const CLEAR: &[&str] =
        &["GITHUB_EVENT_NAME", "GITHUB_REF", "GITHUB_REF_TYPE", "GITHUB_REF_NAME", "GITHUB_SHA", "ALPHA_RELEASE", "RELEASE_PROTECTED_REF"];
    let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().join("packaging/verify-release-ref.sh");
    assert!(script.is_file(), "missing {}", script.display());

    let repo = TestDir::new("rel-ref-gate");
    let git = |args: &[&str]| git_in(repo.path(), args);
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

    type RefGateCase<'a> = (&'a str, &'a [(&'a str, &'a str)], Result<String, &'a str>);
    let cases: &[RefGateCase<'_>] = &[
        (
            "unapproved-non-alpha",
            &[
                ("GITHUB_EVENT_NAME", "workflow_dispatch"),
                ("GITHUB_REF", "refs/heads/feature/unapproved"),
                ("GITHUB_REF_TYPE", "branch"),
                ("GITHUB_REF_NAME", "feature/unapproved"),
                ("GITHUB_SHA", &side_sha),
                ("ALPHA_RELEASE", "false"),
            ],
            Err("refs/heads/main"),
        ),
        (
            "unapproved-alpha",
            &[
                ("GITHUB_EVENT_NAME", "workflow_dispatch"),
                ("GITHUB_REF", "refs/heads/feature/unapproved"),
                ("GITHUB_REF_TYPE", "branch"),
                ("GITHUB_REF_NAME", "feature/unapproved"),
                ("GITHUB_SHA", &side_sha),
                ("ALPHA_RELEASE", "true"),
            ],
            Ok(String::from("allow_signing=false\nallow_publish=false\napproved_sha=\n")),
        ),
        (
            "off-main-lightweight-tag",
            &[
                ("GITHUB_EVENT_NAME", "push"),
                ("GITHUB_REF", "refs/tags/v0.1.0-rc.1"),
                ("GITHUB_REF_TYPE", "tag"),
                ("GITHUB_REF_NAME", "v0.1.0-rc.1"),
                ("GITHUB_SHA", &side_sha),
            ],
            Err("not reachable from protected ref"),
        ),
        (
            "off-main-annotated-tag",
            &[
                ("GITHUB_EVENT_NAME", "push"),
                ("GITHUB_REF", "refs/tags/v0.1.0-rc.2"),
                ("GITHUB_REF_TYPE", "tag"),
                ("GITHUB_REF_NAME", "v0.1.0-rc.2"),
                ("GITHUB_SHA", &side_sha),
            ],
            Err("not reachable from protected ref"),
        ),
        (
            "mismatched-tag-sha",
            &[
                ("GITHUB_EVENT_NAME", "push"),
                ("GITHUB_REF", "refs/tags/v0.1.0-beta.1"),
                ("GITHUB_REF_TYPE", "tag"),
                ("GITHUB_REF_NAME", "v0.1.0-beta.1"),
                ("GITHUB_SHA", &side_sha),
            ],
            Err("disagrees with GITHUB_SHA"),
        ),
        (
            "ok-tag",
            &[
                ("GITHUB_EVENT_NAME", "push"),
                ("GITHUB_REF", "refs/tags/v0.1.0-beta.1"),
                ("GITHUB_REF_TYPE", "tag"),
                ("GITHUB_REF_NAME", "v0.1.0-beta.1"),
                ("GITHUB_SHA", &main_sha),
            ],
            Ok(format!("allow_signing=true\nallow_publish=true\napproved_sha={main_sha}\n")),
        ),
        (
            "main-alpha",
            &[
                ("GITHUB_EVENT_NAME", "workflow_dispatch"),
                ("GITHUB_REF", "refs/heads/main"),
                ("GITHUB_REF_TYPE", "branch"),
                ("GITHUB_REF_NAME", "main"),
                ("GITHUB_SHA", &main_sha),
                ("ALPHA_RELEASE", "true"),
            ],
            Ok(format!("allow_signing=false\nallow_publish=true\napproved_sha={main_sha}\n")),
        ),
        (
            "main-non-alpha",
            &[
                ("GITHUB_EVENT_NAME", "workflow_dispatch"),
                ("GITHUB_REF", "refs/heads/main"),
                ("GITHUB_REF_TYPE", "branch"),
                ("GITHUB_REF_NAME", "main"),
                ("GITHUB_SHA", &main_sha),
                ("ALPHA_RELEASE", "false"),
            ],
            Ok(format!("allow_signing=true\nallow_publish=true\napproved_sha={main_sha}\n")),
        ),
    ];
    for (label, envs, expected) in cases {
        let out = run_bash_gate(repo.path(), &script, CLEAR, envs);
        let (stdout, stderr) = (String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        match expected {
            Ok(exp_out) => {
                assert!(out.status.success(), "{label}: {stderr}");
                assert_eq!(stdout, *exp_out, "{label}");
            }
            Err(needle) => {
                assert!(!out.status.success(), "{label}: expected failure");
                assert!(out.stdout.is_empty(), "{label}: failed gate must not emit outputs");
                assert!(stderr.contains(needle), "{label}: expected `{needle}` in `{stderr}`");
            }
        }
    }
}

#[cfg(unix)]
#[test]
fn draft_release_binding_rejects_commit_mismatch_and_peels_annotated_and_lightweight_tags() {
    const CLEAR: &[&str] = &["RELEASE_TAG", "EXPECTED_SHA", "DRAFT_EXISTS", "DRAFT_IS_DRAFT", "DRAFT_TARGET_COMMITISH"];
    let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().join("packaging/verify-draft-binding.sh");
    assert!(script.is_file(), "missing {}", script.display());

    let repo = TestDir::new("draft-binding-gate");
    let git = |args: &[&str]| git_in(repo.path(), args);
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

    let check = |label: &str, envs: &[(&str, &str)], err_needle: Option<&str>| {
        let out = run_bash_gate(repo.path(), &script, CLEAR, envs);
        let stderr = String::from_utf8_lossy(&out.stderr);
        match err_needle {
            None => assert!(out.status.success(), "{label}: {stderr}"),
            Some(needle) => {
                assert!(!out.status.success(), "{label}: expected failure");
                assert!(stderr.contains(needle), "{label}: expected `{needle}` in `{stderr}`");
            }
        }
    };

    for (label, envs, err_needle) in [
        ("fresh", &[("RELEASE_TAG", "v0.1.0"), ("EXPECTED_SHA", sha_a.as_str()), ("DRAFT_EXISTS", "false")][..], None),
        (
            "draft-mismatch",
            &[
                ("RELEASE_TAG", "v0.1.0"),
                ("EXPECTED_SHA", &sha_b),
                ("DRAFT_EXISTS", "true"),
                ("DRAFT_IS_DRAFT", "true"),
                ("DRAFT_TARGET_COMMITISH", &sha_a),
            ],
            Some("targetCommitish"),
        ),
        (
            "draft-match",
            &[
                ("RELEASE_TAG", "v0.1.0"),
                ("EXPECTED_SHA", &sha_a),
                ("DRAFT_EXISTS", "true"),
                ("DRAFT_IS_DRAFT", "true"),
                ("DRAFT_TARGET_COMMITISH", &sha_a),
            ],
            None,
        ),
    ] {
        check(label, envs, err_needle);
    }

    // Lightweight tag v0.1.0 at commit A: rerun from B fails; rerun from A succeeds.
    git(&["tag", "v0.1.0", &sha_a]);
    check("lw-mismatch", &[("RELEASE_TAG", "v0.1.0"), ("EXPECTED_SHA", &sha_b), ("DRAFT_EXISTS", "false")], Some("peels to"));
    check("lw-match", &[("RELEASE_TAG", "v0.1.0"), ("EXPECTED_SHA", &sha_a), ("DRAFT_EXISTS", "false")], None);
    git(&["tag", "-d", "v0.1.0"]);

    // Annotated tag v0.1.0 at commit A (tag object SHA != commit A): peeled ^{commit} == A.
    git(&["tag", "-a", "v0.1.0", "-m", "annotated release v0.1.0", &sha_a]);
    assert_ne!(git(&["rev-parse", "refs/tags/v0.1.0"]), sha_a, "annotated tag object SHA must differ from commit SHA");
    check("ann-match", &[("RELEASE_TAG", "v0.1.0"), ("EXPECTED_SHA", &sha_a), ("DRAFT_EXISTS", "false")], None);
    check("ann-mismatch", &[("RELEASE_TAG", "v0.1.0"), ("EXPECTED_SHA", &sha_b), ("DRAFT_EXISTS", "false")], Some("peels to"));

    // Already-published release (DRAFT_IS_DRAFT=false) -> fails closed even when commit matches.
    check(
        "already-published",
        &[
            ("RELEASE_TAG", "v0.1.0"),
            ("EXPECTED_SHA", &sha_a),
            ("DRAFT_EXISTS", "true"),
            ("DRAFT_IS_DRAFT", "false"),
            ("DRAFT_TARGET_COMMITISH", &sha_a),
        ],
        Some("already-published"),
    );
}
