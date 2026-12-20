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
fn hv634_bans_http_ws_quic_families_and_single_label_non_loopback_hosts() {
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
