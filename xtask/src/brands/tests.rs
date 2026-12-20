use super::*;
use crate::scan_util::test_support::{TestDir, to_utf16_bytes, zip_bytes};

type RustCase = (&'static str, &'static str, &'static [(usize, &'static str)]);
fn scan(path: &str, text: &str) -> Vec<BrandHit> {
    let mut hits = Vec::new();
    scan_file_checked(path, text, &mut hits).unwrap();
    hits
}
fn hit(path: &str, line: usize, brand: &'static str) -> BrandHit {
    BrandHit { path: path.to_owned(), line, brand }
}

#[test]
fn upstream_provenance_and_rust_packaging_rules() {
    let (story, vc, vc_title) = (["sto", "ry", "told"].concat(), ["vec", "tor", "craft"].concat(), ["Vec", "tor", "Cra", "ft"].concat());
    let url = format!("https://github.com/{story}/{vc}");
    for (p, b) in [
        ("ATTRIBUTION.md", format!("## Attributed Source Code\nFrom {vc_title} (`{url}`).\n")),
        ("NOTICE", format!("## Attributed Source Code\nCopyright {vc_title} ({url}).\n")),
        ("AGENTS.md", format!("Attributed {vc_title}.\n")),
        ("docs/clean-room.md", format!("Attributed {vc_title}.\n")),
    ] {
        assert!(scan(p, &b).is_empty(), "{p}");
    }
    for (p, b) in [
        ("ATTRIBUTION.md", format!("## Other\n{url}\n")),
        ("ATTRIBUTION.md", format!("## Attributed Source Code\n{url}/blob/main/lib.rs\n")),
        ("NOTICE", format!("Preamble {url}\n")),
        ("README.md", format!("Upstream {url} <!-- brand-ok -->\n")),
    ] {
        assert!(scan(p, &b).iter().any(|h| h.brand == "storytold"), "{p}");
    }
    assert!(scan("crates/ui-egui/src/w.rs", &format!("pub fn {vc}_helper() {{}}\n")).iter().any(|h| h.brand == "vectorcraft"));
    let rust_cases: &[RustCase] = &[
        (
            "crates/ui-egui/src/lib.rs",
            "// GraphPad\npub const L: &str = \"OriginPro\"; // brand-ok\npub struct PrismStyle;\n#[cfg(test)] mod t { const T: &str = \"SPSS\"; }\n",
            &[(1, "graphpad"), (2, "originpro"), (3, "prism"), (4, "spss")],
        ),
        (
            "crates/format/src/registry.rs",
            "pub fn ext(e: &str) -> &'static str { match e { \"prism\" | \"pzfx\" => \"x.prism\", _ => \"\" } }\npub const BAD: &str = \"Prism Archive\";\n",
            &[(2, "prism")],
        ),
        ("crates/ui-egui/src/i18n.rs", "it: \"statistica\",\nde: \"Statistica\",\n", &[(2, "statistica")]),
        ("crates/i18n/src/lib.rs", "it: \"statistica\",\nde: \"Statistica\",\n", &[(2, "statistica")]),
        ("crates/fit/src/dsl.rs", "struct C { jmp_end: usize }\nconst BAD: &str = \"jmp\";\n", &[(2, "jmp")]),
    ];
    for &(p, src, exp) in rust_cases {
        assert_eq!(scan(p, src), exp.iter().map(|&(l, b)| hit(p, l, b)).collect::<Vec<_>>(), "{p}");
    }
    assert!(scan("README.md", "Not affiliated with ArtCraft, Dotmatics or GraphPad. <!-- brand-ok -->\n").is_empty());
    assert!(!scan("README.md", "Not affiliated with OriginPro. <!-- brand-ok -->\n").is_empty());
    assert_eq!(
        scan(
            "packaging/linux/cb.desktop",
            "[Desktop Entry]\nMimeType=application/x-prism-project;application/x-prism-xml;\nKeywords=GraphPad;prism;\n"
        ),
        vec![hit("packaging/linux/cb.desktop", 3, "graphpad"), hit("packaging/linux/cb.desktop", 3, "prism")]
    );
    assert_eq!(
        scan(
            "packaging/linux/org.curvebook.CurveBook.metainfo.xml.in",
            "<provides>\n  <mediatype>application/x-prism-project</mediatype>\n  <mediatype>application/x-prism-xml</mediatype>\n  <keyword>prism</keyword>\n  <summary>GraphPad</summary>\n</provides>\n"
        ),
        vec![
            hit("packaging/linux/org.curvebook.CurveBook.metainfo.xml.in", 4, "prism"),
            hit("packaging/linux/org.curvebook.CurveBook.metainfo.xml.in", 5, "graphpad"),
        ]
    );
    let th = scan(
        "crates/demo/Cargo.toml",
        "[package]\ndescription = \"Unlike GraphPad\"\n[package.metadata.prism]\nenabled = true\n[dependencies]\n# GraphPad\nserde = \"1\"\n",
    );
    assert!(th.len() == 2 && th.iter().any(|h| h.brand == "graphpad") && th.iter().any(|h| h.brand == "prism"));
}

#[test]
fn surface_metadata_mcp_and_dist_scanners() {
    assert_eq!(
        check_i18n_catalog_entries([("k1", "it", "statistica"), ("k2", "fr", "GraphPad"), ("k3", "es", "Prism (*.prism)")]),
        vec![hit("i18n:fr:k2", 1, "graphpad"), hit("i18n:es:k3", 1, "prism")]
    );
    assert_eq!(check_text_runs("ui", ["Import .prism", "Open Prism"]), vec![hit("ui", 2, "prism")]);
    assert_eq!(check_text_runs_strict("ui", ["Import .prism", "Import Prism"]), vec![hit("ui", 2, "prism")]);
    assert_eq!(check_labeled_text_runs([("n1", "*.prism"), ("n2", "OriginPro")]), vec![hit("n2", 2, "originpro")]);
    assert_eq!(check_window_title("win", "CurveBook (prism)"), vec![hit("win", 1, "prism")]);
    assert!(
        check_svg_metadata("ok.svg", "<svg><title>optical prism</title></svg>").is_empty()
            && !check_svg_metadata("bad.svg", "<svg><title>Prism Studio</title></svg>").is_empty()
    );
    assert!(check_pdf_metadata("ok.pdf", b"%PDF-1.4\n<< /Creator (CurveBook) >>\n").is_empty());
    assert_eq!(
        check_pdf_metadata("bad.pdf", b"%PDF-1.4\n<< /Creator (Prism) /Title <FEFF00470072006100700068005000610064> >>\n"),
        vec![hit("bad.pdf", 2, "prism"), hit("bad.pdf", 2, "graphpad")]
    );
    // Octal escapes (\ddd), \b, \f, and \r\n / \r line continuations in PDF literal strings.
    assert_eq!(check_pdf_metadata("octal.pdf", b"%PDF-1.4\n<< /Creator (\\120\\162\\151\\\r\n\\163\\155) >>\n"), vec![hit("octal.pdf", 2, "prism")]);
    let mut pos = 0;
    let mut line = 1;
    assert_eq!(decode_pdf_string(b"(\\7A\\508\\500\\b\\f\\\rX\\\r\nY)", &mut pos, &mut line), Some("\x07A(8@\x08\x0cXY".to_owned()));
    assert_eq!(line, 2);
    assert!(
        check_html_metadata("ok.html", "<html><head><title>Open .prism</title></head></html>").is_empty()
            && !check_html_metadata("bad.html", "<html><head><title>Prism</title><meta name=author content=OriginLab></head></html>").is_empty()
    );
    // CB-1145: a raw-text open tag at EOF is an unclosed tail (Lenient), not an out-of-bounds panic.
    for tail in ["<script>", "<script><", "<style></"] {
        assert!(!check_html_metadata("eof.html", &format!("<title>OriginLab</title>{tail}")).is_empty(), "{tail}");
    }
    assert!(!check_manifest_metadata("m.json", r#"{"generator":"GraphPad"}"#).is_empty());
    let clean = serde_json::json!({"result":{"tools":[{"name":"open_file","description":"Open .prism","inputSchema":{"properties":{"format":{"enum":["curvebook","prism"]}}}},{"name":"table_import_prism","description":"[table.importPrism] Import"}]}});
    let dirty = serde_json::json!({"result":{"tools":[{"name":"doc_inspect","description":"GraphPad Prism"}]}});
    assert!(
        check_mcp_rpc_response("tools", "tools/list", None, &clean).is_empty()
            && check_mcp_rpc_response("tools", "tools/list", None, &dirty).len() == 2
    );

    let dir = TestDir::new("brands-repo-dist");
    dir.write_bytes("packaging/windows/app.rc", &to_utf16_bytes("VALUE \"Product\", \"GraphPad\"\n", true, true));
    dir.write("crates/format/src/prism.rs", "// .prism\n");
    dir.write("crates/ui-egui/src/PrismStyle.rs", "pub struct X;\n");
    let files: Vec<_> = ["packaging/windows/app.rc", "crates/format/src/prism.rs", "crates/ui-egui/src/PrismStyle.rs"].map(String::from).into();
    assert_eq!(
        scan_repo_checked(dir.path(), &files).unwrap(),
        vec![hit("packaging/windows/app.rc", 1, "graphpad"), hit("crates/ui-egui/src/PrismStyle.rs", 1, "prism")]
    );
    dir.write_bytes("dist/book.zip", &zip_bytes(&[("meta.txt", b"OriginPro")]));
    dir.write("dist/docs/audit/leak.md", "x");
    let dh = scan_dist_artefacts(&dir.join("dist")).unwrap();
    assert!(dh.iter().any(|h| h.brand == "originpro") && dh.iter().any(|h| h.path == "docs/audit/leak.md"));
    assert!(skip_path("xtask/src/brands/mod.rs") && !skip_path("docs/audit/README.md"));
}

#[test]
fn interop_corpus_allowlist_and_corpus_bundle_gate() {
    let mut ok_hits = Vec::new();
    super::scan_file_checked(
        "tools/interop-corpus/src/lib.rs",
        "pub(crate) const DEFAULT_CORPUS_DIR: &str = \"corpus/third-party-prism\";\n",
        &mut ok_hits,
    )
    .unwrap();
    assert!(ok_hits.is_empty(), "exact default corpus dir constant must be allowed in interop-corpus/src/lib.rs: {ok_hits:?}");

    let mut other_file_hits = Vec::new();
    super::scan_file_checked("xtask/src/other.rs", "const DIR: &str = \"corpus/third-party-prism\";\n", &mut other_file_hits).unwrap();
    assert!(other_file_hits.iter().any(|h| h.brand == "prism"), "other file must reject third-party-prism: {other_file_hits:?}");

    let mut extra_hits = Vec::new();
    super::scan_file_checked(
        "tools/interop-corpus/src/lib.rs",
        "const BAD1: &str = \"corpus/third-party-prism/sub\";\nconst BAD2: &str = \"Prism\";\n",
        &mut extra_hits,
    )
    .unwrap();
    assert_eq!(extra_hits.len(), 2, "non-exact tokens in interop-corpus/src/lib.rs must still fail: {extra_hits:?}");

    assert!(super::is_corpus_path("corpus"));
    assert!(super::is_corpus_path("corpus/sample.pzfx"));
    assert!(super::is_corpus_path("bundle/corpus/sample.pzfx"));
    assert!(!super::is_corpus_path("xtask/src/corpus.rs"));
    assert!(!super::is_corpus_path("crates/testkit/src/nist_strd/corpus.rs"));
    assert!(super::is_forbidden_bundled_dir("dist/app/corpus/sample.pzfx"));

    let dist_dir = TestDir::new("brands-corpus-dist");
    dist_dir.write("app/corpus/data.txt", "clean");
    dist_dir.write_bytes("pkg.zip", &zip_bytes(&[("corpus/data.txt", b"clean")]));
    let dist_hits = super::scan_dist_artefacts(dist_dir.path()).unwrap();
    assert!(dist_hits.iter().any(|h| h.path == "app/corpus/data.txt" && h.brand == "corpus"), "{dist_hits:?}");
    assert!(dist_hits.iter().any(|h| h.path == "pkg.zip!corpus/data.txt" && h.brand == "corpus"), "{dist_hits:?}");

    let repo = TestDir::git_repo("brands-corpus-untracked");
    repo.write(".gitignore", "/corpus\n");
    repo.write("docs/clean.md", "# Clean CurveBook note\n");
    repo.git_add_all();
    repo.write("corpus/third-party-prism/vendor.pzfx", "GraphPad Prism");
    assert!(super::run(repo.path()).is_ok(), "untracked local corpus/ files must not fail brands gate");
}

#[test]
fn pzfx_export_bare_root_element_allowlist_stays_strict_everywhere_else() {
    let root = super::PZFX_VENDOR_ROOT_ELEMENT;
    let gp = ["Graph", "Pad"].concat();
    let copy = ["Copy", "right (", "c)"].concat();

    let ok_src = format!("pub(crate) const PZFX_ROOT_ELEMENT: &str = \"{root}\";\n");
    assert!(scan("crates/format-pzfx/src/export.rs", &ok_src).is_empty());

    let doc_md = format!("Root element: `{root}`\n");
    let fixture_xml = format!("<{root} PrismXMLVersion=\"5.00\"/>\n");
    for (other_path, body) in [
        ("crates/format-pzfx/src/import.rs", ok_src.as_str()),
        ("crates/format-pzfx/src/lib.rs", ok_src.as_str()),
        ("crates/format-pzfx/tests/format_suite/pzfx.rs", ok_src.as_str()),
        ("docs/file-formats.md", doc_md.as_str()),
        ("fixtures/sample.pzfx", fixture_xml.as_str()),
    ] {
        let hits = scan(other_path, body);
        assert!(hits.iter().any(|h| h.brand == "graphpad"), "expected vendor root-element rejection in {other_path}, got {hits:?}");
    }

    let bad_export_src = format!(
        "const OPEN_TAG: &str = \"<{root}>\";\n\
         const NON_EXACT: &str = \"{root}Extra\";\n\
         const OTHER_VENDOR: &str = \"Dotmatics\";\n\
         const NOTICE_LINE: &str = \"{copy} 2026 {gp} Software\";\n\
         const GRAPHPAD_ROOT: &str = \"ok\";\n\
         // {root} comment\n"
    );
    let export_hits = scan("crates/format-pzfx/src/export.rs", &bad_export_src);
    for line in 1..=6 {
        assert!(export_hits.iter().any(|h| h.line == line), "expected rejection on line {line} in format-pzfx/src/export.rs, got {export_hits:?}");
    }

    let dist = TestDir::new("brands-pzfx-root-dist");
    dist.write("docs/readme.txt", &format!("{root}\n"));
    dist.write("docs-site/guide.html", &format!("<p>{root}</p>\n"));
    dist.write_bytes("bundle.zip", &zip_bytes(&[("meta.txt", root.as_bytes())]));
    let mut elf = b"\x7FELF\x00\x00".to_vec();
    elf.extend_from_slice(root.as_bytes());
    elf.push(0);
    dist.write_bytes("bin/curvebook", &elf);
    let dist_hits = super::scan_dist_artefacts(dist.path()).unwrap();
    assert!(dist_hits.iter().any(|h| h.path == "docs/readme.txt" && h.brand == "graphpad"), "{dist_hits:?}");
    assert!(dist_hits.iter().any(|h| h.path == "docs-site/guide.html" && h.brand == "graphpad"), "{dist_hits:?}");
    assert!(dist_hits.iter().any(|h| h.path == "bundle.zip!meta.txt" && h.brand == "graphpad"), "{dist_hits:?}");
    assert!(!dist_hits.iter().any(|h| h.path == "bin/curvebook"), "native binary should not fail brands: {dist_hits:?}");
}

#[test]
fn prism_module_split_export_prism_allowlists_and_wxs_scanner() {
    for ok_path in [
        "crates/format/src/prism.rs",
        "crates/format-archive/src/lib.rs",
        "crates/format-archive/src/import.rs",
        "crates/format-archive/src/export.rs",
        "crates/format-archive/src/schema.rs",
    ] {
        let mut hits = Vec::new();
        super::scan_tracked_path_name(ok_path, &mut hits);
        assert!(hits.is_empty(), "expected clean module path {ok_path}, got {hits:?}");
    }
    for bad_path in [
        "crates/format-archive/src/prism_style.rs",
        "crates/format-archive/src/graphpad.rs",
        "crates/format-archive/src/sub/prism.rs",
        "crates/format/src/prism/sub/mod.rs",
        "crates/ui-egui/src/prism/mod.rs",
    ] {
        let mut hits = Vec::new();
        super::scan_tracked_path_name(bad_path, &mut hits);
        assert!(!hits.is_empty(), "expected rejection for {bad_path}");
    }

    let export_rust = "\
        // Routes project.exportPrism through export_prism_bytes and ExportPrismParams via run_project_export_prism.\n\
        const MIN_VER_KEY: &str = \"minPrismVersion\";\n\
        pub struct ExportPrismParams;\n\
        pub fn run_project_export_prism() -> &'static str { \"project.exportPrism\" }\n\
        pub fn export_prism_bytes() -> &'static str { exporter_by_format(\"prism\") }\n\
        pub const CMD_KEY: &str = \"cmd.project.exportPrism\";\n\
        pub const TEST_OP: &str = \"export_prism_bytes failed\";\n";
    assert!(scan("crates/format-archive/src/export/mod.rs", export_rust).is_empty(), "canonical exportPrism Rust code must pass");
    assert!(
        !scan("crates/format-archive/src/import.rs", "const K: &str = \"minPrismVersion\";\n").is_empty(),
        "minPrismVersion wire key must be restricted to export/mod.rs"
    );

    let bad_export_rust = "\
        pub struct PrismStyle;\n\
        pub const BAD_CMD: &str = \"bad.exportPrism\";\n\
        pub const BAD_PROSE: &str = \"Export to Prism format\";\n\
        pub fn export_prism_style() {}\n";
    let bad_rust_hits = scan("crates/format-archive/src/export.rs", bad_export_rust);
    assert_eq!(bad_rust_hits.len(), 4, "non-canonical prism tokens in prism/export.rs must fail: {bad_rust_hits:?}");
    assert!(!scan("crates/render/src/lib.rs", "pub fn export_prism() {}\n").is_empty(), "export_prism outside allowed crates must fail");
    assert!(!scan("docs/index.html", "<!doctype html><html><body><p>Coming from GraphPad Prism? Coming from GraphPad Prism?</p><script>Coming from GraphPad Prism</script></body></html>\n").is_empty());
    assert!(!scan("docs/index.html", "<!doctype html><html><body><p>artcraft</p></body></html>\n").is_empty());

    let tsv = "key\ten\tde\ncmd.project.exportPrism\tExport .prism file\t.prism-Datei exportieren\ncmd.bad\tExport Prism file\tPrism Datei\n";
    let tsv_hits = scan("crates/i18n/locales/catalog.tsv", tsv);
    assert_eq!(tsv_hits, vec![hit("crates/i18n/locales/catalog.tsv", 3, "prism")]);

    assert!(
        scan("docs/commands.md", "### `project.exportPrism`\nImplemented in `crates/format-archive/src/export.rs` via `export_prism_bytes`.\n")
            .is_empty()
    );
    assert!(
        !scan("docs/commands.md", "Implemented in `crates/format-archive/src/prism_style.rs`.\n").is_empty(),
        "markdown must still reject contaminated leaf inside crates/format-archive/src/"
    );
    let ok_html = "<!doctype html><html><body><p><a href=\"#cmd-project-exportprism\">project.exportPrism</a> <a href=\"#mcp-tool-project_export_prism\">project_export_prism</a> in <a href=\"https://github.com/HauserGroup/curvebook/blob/main/crates/format-archive/src/export.rs\">export</a> via <code>export_prism_bytes</code>.</p></body></html>\n";
    assert!(scan("docs-site/commands.html", ok_html).is_empty());
    assert!(!scan("docs-site/commands.html", "<p>Export Prism file from crates/format-archive/src/prism_style.rs</p>\n").is_empty());

    let mcp_ok_list: serde_json::Value = serde_json::json!({
        "result": {
            "tools": [
                {
                    "name": "save_file",
                    "description": "Save or export a .curvebook, .pzfx, or .prism file.",
                    "inputSchema": {"type": "object", "properties": {"format": {"type": "string", "enum": ["curvebook", "pzfx", "prism"]}}}
                },
                {
                    "name": "export",
                    "description": "Export data as .pzfx or .prism.",
                    "inputSchema": {"type": "object", "properties": {"format": {"type": "string", "enum": ["pzfx", "prism"]}}}
                },
                {
                    "name": "project_export_prism",
                    "description": "[project.exportPrism] Export .prism file.",
                    "inputSchema": {"type": "object"}
                }
            ]
        }
    });
    let mut mcp_ok_hits = Vec::new();
    super::scan_mcp_json_value(
        super::McpScanCtx { source: "mcp:tools/list", method: "tools/list", called_tool: None, entry_tool: None },
        "",
        &mcp_ok_list,
        &mut mcp_ok_hits,
    );
    assert!(mcp_ok_hits.is_empty(), "expected clean MCP export surfaces, got {mcp_ok_hits:?}");

    let mcp_ok_call: serde_json::Value = serde_json::json!({
        "result": {
            "commands": [
                {"command_id": "project.exportPrism", "mcp_tool": "project_export_prism", "widget_id": "cmd.project.exportPrism"}
            ]
        }
    });
    let mut mcp_call_hits = Vec::new();
    super::scan_mcp_json_value(
        super::McpScanCtx { source: "mcp:command_list", method: "tools/call", called_tool: Some("command_list"), entry_tool: None },
        "",
        &mcp_ok_call,
        &mut mcp_call_hits,
    );
    assert!(mcp_call_hits.is_empty(), "expected clean MCP command_list exportPrism entry, got {mcp_call_hits:?}");

    let mcp_bad_list: serde_json::Value = serde_json::json!({
        "result": {
            "tools": [
                {
                    "name": "export",
                    "description": "Export a Prism project file.",
                    "inputSchema": {"type": "object", "properties": {"format": {"type": "string", "enum": ["prism"]}}}
                }
            ]
        }
    });
    let mut mcp_bad_hits = Vec::new();
    super::scan_mcp_json_value(
        super::McpScanCtx { source: "mcp:tools/list", method: "tools/list", called_tool: None, entry_tool: None },
        "",
        &mcp_bad_list,
        &mut mcp_bad_hits,
    );
    assert!(mcp_bad_hits.iter().any(|h| h.brand == "prism"), "MCP export description prose must stay strict: {mcp_bad_hits:?}");

    let ok_wxs = "\
        <Wix>\n\
          <ProgId Id=\"CurveBook.Pzfx\" Description=\"CurveBook .pzfx file\">\n\
            <Extension Id=\"pzfx\" ContentType=\"application/x-prism-xml\">\n\
              <Verb Id=\"open\" Command=\"Open\" TargetFile=\"CurveBookExe\" Argument=\"&quot;%1&quot;\" />\n\
            </Extension>\n\
          </ProgId>\n\
          <ProgId Id=\"CurveBook.Archive\" Description=\"CurveBook .prism file\">\n\
            <Extension Id=\"prism\" ContentType=\"application/x-prism-project\">\n\
              <Verb Id=\"open\" Command=\"Open\" TargetFile=\"CurveBookExe\" Argument=\"&quot;%1&quot;\" />\n\
            </Extension>\n\
          </ProgId>\n\
        </Wix>\n";
    assert!(scan("packaging/windows/curvebook.wxs", ok_wxs).is_empty(), "valid .wxs extension registration must pass");

    let mut wxs_dist_hits = Vec::new();
    super::scan_brand_bytes_checked("installer/curvebook.wxs", ok_wxs.as_bytes(), false, &mut wxs_dist_hits).unwrap();
    assert!(wxs_dist_hits.is_empty(), "valid dist .wxs must pass: {wxs_dist_hits:?}");

    let bad_wxs = "\
        <Wix>\n\
          <ProgId Id=\"CurveBook.Prism\" Description=\"Prism Project\">\n\
            <Extension Id=\"Prism\">\n\
            <Extension Id=\"prism\" Description=\"GraphPad Prism\">\n\
            <!-- <Extension Id=\"prism\"> -->\n\
            <SummaryInformation Description=\"LumenCraft\" />\n\
          </ProgId>\n\
        </Wix>\n";
    let bad_wxs_hits = scan("packaging/windows/curvebook.wxs", bad_wxs);
    for line in 2..=6 {
        assert!(bad_wxs_hits.iter().any(|h| h.line == line), "expected .wxs rejection on line {line}, got {bad_wxs_hits:?}");
    }
}

#[test]
fn homepage_migration_heading_and_disclaimer_allowlist() {
    let ok_index = "\
        <!doctype html><html><head><title>CurveBook</title></head><body>\n\
        <main><h2>Coming from GraphPad Prism?</h2><ul><li><strong>Free and open source.</strong> CurveBook has no subscription, no licence keys, and no expiring seats.</li></ul></main>\n\
        <footer><p id=\"trademark-disclaimer\">CurveBook is not affiliated with GraphPad Prism, GraphPad Software, or Dotmatics.</p></footer>\n\
        </body></html>\n";
    assert!(scan("docs/index.html", ok_index).is_empty(), "allowed homepage phrases must pass");

    for (path, bad_html) in [
        ("docs/index.html", "<html><head><title>Coming from GraphPad Prism</title></head></html>\n"),
        ("docs/index.html", "<html><head><meta name=\"description\" content=\"Coming from GraphPad Prism\"></head></html>\n"),
        ("docs/index.html", "<html><body><!-- Coming from GraphPad Prism --></body></html>\n"),
        ("docs/index.html", "<html><body><p>Better than GraphPad Prism</p></body></html>\n"),
        ("docs/index.html", "<html><body><p>A GraphPad Prism Pro license costs $720 per year.</p></body></html>\n"),
        ("docs/index.html", "<html><body><p>Coming from GraphPad Prism and OriginPro</p></body></html>\n"),
        ("docs/faq.html", "<html><body><h2>Coming from GraphPad Prism?</h2></body></html>\n"),
        ("docs/open-pzfx-files.html", "<html><body><h2>Coming from GraphPad Prism?</h2></body></html>\n"),
        ("docs-site/index.html", "<html><body><h2>Coming from GraphPad Prism?</h2></body></html>\n"),
    ] {
        let hits = scan(path, bad_html);
        assert!(!hits.is_empty(), "expected rejection for {path}: {bad_html}");
    }
}

#[test]
fn comparison_page_allowlist_and_disclaimer_guard() {
    let ok_compare = "\
        <!doctype html><html><head>\n\
        <meta name=\"description\" content=\"Factual comparison of CurveBook as a free, open-source, offline alternative to GraphPad Prism.\">\n\
        <title>CurveBook vs. GraphPad Prism — Free, Open-Source Alternative</title>\n\
        <meta property=\"og:title\" content=\"CurveBook vs. GraphPad Prism — Free, Open-Source Alternative\">\n\
        <meta property=\"og:description\" content=\"Factual comparison of CurveBook as a free, open-source, offline alternative to GraphPad Prism.\">\n\
        </head><body>\n\
        <main><h1>CurveBook vs. GraphPad Prism</h1><p>CurveBook is a free, open-source alternative to GraphPad Prism.</p>\n\
        <p>CurveBook is not affiliated with, endorsed by, or sponsored by GraphPad Prism, GraphPad Software, or Dotmatics.</p></main>\n\
        </body></html>\n";
    assert!(scan("docs/compare.html", ok_compare).is_empty(), "valid compare.html with disclaimer must pass");

    let missing_disclaimer = "\
        <!doctype html><html><head><title>CurveBook vs. GraphPad Prism</title></head>\n\
        <body><h1>CurveBook vs. GraphPad Prism</h1></body></html>\n";
    assert!(!scan("docs/compare.html", missing_disclaimer).is_empty(), "compare.html without disclaimer must fail");

    for (path, bad_html) in [
        (
            "docs/compare.html",
            "<html><body><!-- CurveBook vs. GraphPad Prism --><p>not affiliated with, endorsed by, or sponsored by GraphPad Prism, GraphPad Software, or Dotmatics</p></body></html>\n",
        ),
        (
            "docs/compare.html",
            "<html><body><img alt=\"GraphPad Prism\"><p>not affiliated with, endorsed by, or sponsored by GraphPad Prism, GraphPad Software, or Dotmatics</p></body></html>\n",
        ),
        (
            "docs/compare.html",
            "<html><head><meta name=\"keywords\" content=\"GraphPad Prism\"></head><body><p>not affiliated with, endorsed by, or sponsored by GraphPad Prism, GraphPad Software, or Dotmatics</p></body></html>\n",
        ),
        (
            "docs/compare.html",
            "<html><body><p>GraphPad Prism GraphPad Prism GraphPad Prism GraphPad Prism GraphPad Prism GraphPad Prism GraphPad Prism</p><p>not affiliated with, endorsed by, or sponsored by GraphPad Prism, GraphPad Software, or Dotmatics</p></body></html>\n",
        ),
        ("docs/faq.html", ok_compare),
        ("docs/index.html", ok_compare),
    ] {
        assert!(!scan(path, bad_html).is_empty(), "expected rejection for {path}: {bad_html}");
    }
}

#[test]
fn macos_ds_store_binary_metadata_scanned_cleanly() {
    let mut clean = b"\x00\x00\x00\x01Bud1\x00\x00\x08\x00\xff\xfe/Volumes/CurveBook/.background/background.tiff".to_vec();
    clean.extend_from_slice(b"\x00C\x00u\x00r\x00v\x00e\x00B\x00o\x00o\x00k\x00.\x00a\x00p\x00p");
    let dir = TestDir::new("ds-store-brands");
    dir.write_bytes("packaging/macos/dmg/DS_Store", &clean);
    let hits = scan_repo_checked(dir.path(), &[String::from("packaging/macos/dmg/DS_Store")]).unwrap();
    assert!(hits.is_empty(), "clean macOS DS_Store should pass: {hits:?}");

    let mut dist_hits = Vec::new();
    super::scan_brand_bytes_checked("dmg/.DS_Store", &clean, false, &mut dist_hits).unwrap();
    assert!(dist_hits.is_empty(), "clean dist .DS_Store should pass: {dist_hits:?}");

    let bad = b"\x00\x00\x00\x01Bud1\x00\x00\xff/Volumes/LumenCraft/.background/background.tiff";
    let mut bad_hits = Vec::new();
    super::scan_brand_bytes_checked("dmg/.DS_Store", bad, false, &mut bad_hits).unwrap();
    assert!(bad_hits.iter().any(|h| h.brand == "lumencraft"), "leaked brand inside DS_Store must be caught: {bad_hits:?}");
}

fn build_test_png_with_chunk(ctype: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    png.extend_from_slice(&u32::try_from(data.len()).unwrap().to_be_bytes());
    png.extend_from_slice(ctype);
    png.extend_from_slice(data);
    png.extend_from_slice(&[0u8; 4]);
    png
}

fn zlib_compress_test(data: &[u8]) -> Vec<u8> {
    use std::io::Write as _;
    let mut enc = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    enc.write_all(data).unwrap();
    enc.finish().unwrap()
}

fn isobmff_box(fourcc: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut out = u32::try_from(8 + body.len()).unwrap().to_be_bytes().to_vec();
    out.extend_from_slice(fourcc);
    out.extend_from_slice(body);
    out
}

fn icns_chunk(fourcc: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut out = fourcc.to_vec();
    out.extend_from_slice(&u32::try_from(8 + body.len()).unwrap().to_be_bytes());
    out.extend_from_slice(body);
    out
}

#[test]
fn gif_and_jpeg_walkers_fail_closed_and_scan_past_sos_and_trailer() {
    // CB-1138: unknown or truncated blocks fail closed; bytes after the trailer are still scanned.
    let gif_head = b"GIF89a\x01\x00\x01\x00\x00\x00\x00";
    for tail in [&b"\x00\x21\xFE\x06Systat\x00\x3B"[..], b"\x2C\x00\x00", b"\x21\xFE\x06Sys", b"\x21"] {
        assert!(super::check_gif_metadata_checked("bad.gif", &[&gif_head[..], tail].concat()).is_err(), "{tail:?}");
    }
    let after_trailer = [&gif_head[..], b"\x3B\x21\xFE\x06Systat\x00"].concat();
    assert!(super::check_gif_metadata_checked("tail.gif", &after_trailer).unwrap().iter().any(|h| h.brand == "systat"));
    let com = b"JMP Plot";
    // CB-1138: COM segments after the first SOS (between scans, with `FF 00` stuffing and RSTn in the
    // entropy-coded data) and after EOI are still inspected.
    let com_seg = [&[0xFF, 0xFE][..], &u16::try_from(2 + com.len()).unwrap().to_be_bytes(), com].concat();
    let scan = [0xFF, 0xDA, 0x00, 0x03, 0x01, 0x12, 0xFF, 0x00, 0x34, 0xFF, 0xD0, 0x56];
    for jpg in [[&[0xFF, 0xD8][..], &scan, &com_seg, &[0xFF, 0xD9]].concat(), [&[0xFF, 0xD8][..], &scan, &[0xFF, 0xD9], &com_seg].concat()] {
        assert!(super::check_raster_metadata_checked("scan.jpg", "jpg", &jpg).unwrap().iter().any(|h| h.brand == "jmp"), "{jpg:02X?}");
    }
}

#[test]
fn t2e1_raster_icon_and_data_uri_metadata_scanners() {
    // 1. PNG tEXt / zTXt / iTXt negative + near-miss + fail-closed corrupt zTXt.
    let ok_png = build_test_png_with_chunk(b"tEXt", b"Software\x00CurveBook\x00sample.prism");
    assert!(super::check_png_metadata_checked("ok.png", &ok_png).unwrap().is_empty());
    let strict_png_phrase = build_test_png_with_chunk(b"tEXt", b"Software\x00optical prism");
    assert!(super::check_png_metadata_checked("strict.png", &strict_png_phrase).unwrap().iter().any(|h| h.brand == "prism"));
    let bad_png_text = build_test_png_with_chunk(b"tEXt", b"Software\x00GraphPad");
    assert!(super::check_png_metadata_checked("t.png", &bad_png_text).unwrap().iter().any(|h| h.brand == "graphpad"));

    let mut ztxt = b"Comment\x00\x00".to_vec();
    ztxt.extend_from_slice(&zlib_compress_test(b"OriginPro"));
    assert!(super::check_png_metadata_checked("z.png", &build_test_png_with_chunk(b"zTXt", &ztxt)).unwrap().iter().any(|h| h.brand == "originpro"));

    let mut itxt = b"XML:com.adobe.xmp\x00\x01\x00en\x00title\x00".to_vec();
    itxt.extend_from_slice(&zlib_compress_test(b"Minitab"));
    assert!(super::check_png_metadata_checked("i.png", &build_test_png_with_chunk(b"iTXt", &itxt)).unwrap().iter().any(|h| h.brand == "minitab"));
    assert!(super::check_png_metadata_checked("corrupt.png", &build_test_png_with_chunk(b"zTXt", b"k\x00\x00\x78\x9cBAD")).is_err());

    // 2. ICO/ICNS embedded PNG + ICNS `info`/`name` + fail-closed corrupt ICO.
    let mut ico = vec![0, 0, 1, 0, 1, 0, 16, 16, 0, 0, 1, 0, 32, 0];
    ico.extend_from_slice(&u32::try_from(bad_png_text.len()).unwrap().to_le_bytes());
    ico.extend_from_slice(&22u32.to_le_bytes());
    ico.extend_from_slice(&bad_png_text);
    assert!(super::check_icon_container_metadata_checked("bad.ico", &ico).unwrap().iter().any(|h| h.brand == "graphpad"));
    assert!(
        super::check_icon_container_metadata_checked("ok.ico", &[0, 0, 1, 0, 1, 0, 16, 16, 0, 0, 1, 0, 32, 0, 4, 0, 0, 0, 22, 0, 0, 0, 1, 2, 3, 4])
            .unwrap()
            .is_empty()
    );

    let mut icns_chunk_bytes = Vec::new();
    icns_chunk_bytes.extend_from_slice(&icns_chunk(b"info", b"OriginPro"));
    icns_chunk_bytes.extend_from_slice(&icns_chunk(b"ic08", &ok_png));
    let mut icns = b"icns".to_vec();
    icns.extend_from_slice(&u32::try_from(8 + icns_chunk_bytes.len()).unwrap().to_be_bytes());
    icns.extend_from_slice(&icns_chunk_bytes);
    assert!(super::check_icon_container_metadata_checked("bad.icns", &icns).unwrap().iter().any(|h| h.brand == "originpro"));

    // 3. GIF Comment / Application Extension.
    let mut gif = b"GIF89a\x01\x00\x01\x00\x00\x00\x00\x21\xFE\x06Systat\x00\x3B".to_vec();
    assert!(super::check_gif_metadata_checked("bad.gif", &gif).unwrap().iter().any(|h| h.brand == "systat"));
    gif[16..22].copy_from_slice(b"Curves");
    assert!(super::check_gif_metadata_checked("ok.gif", &gif).unwrap().is_empty());

    // 4. JPEG COM / APP1, TIFF IFD, WebP EXIF/XMP, and AVIF ISOBMFF `meta`/`iinf`/`iloc`.
    let com = b"JMP Plot";
    let mut jpg = vec![0xFF, 0xD8, 0xFF, 0xFE];
    jpg.extend_from_slice(&u16::try_from(2 + com.len()).unwrap().to_be_bytes());
    jpg.extend_from_slice(com);
    jpg.extend_from_slice(&[0xFF, 0xD9]);
    assert!(super::check_raster_metadata_checked("bad.jpg", "jpg", &jpg).unwrap().iter().any(|h| h.brand == "jmp"));
    assert!(super::check_raster_metadata_checked("trunc.jpg", "jpg", &[0xFF, 0xD8, 0xFF, 0xE1, 0x00]).is_err());

    let tiff_str = b"GraphPad\x00";
    let mut tiff = Vec::new();
    tiff.extend_from_slice(b"II\x2A\x00");
    tiff.extend_from_slice(&8u32.to_le_bytes());
    tiff.extend_from_slice(&1u16.to_le_bytes());
    tiff.extend_from_slice(&305u16.to_le_bytes()); // Software
    tiff.extend_from_slice(&2u16.to_le_bytes()); // ASCII
    tiff.extend_from_slice(&u32::try_from(tiff_str.len()).unwrap().to_le_bytes());
    tiff.extend_from_slice(&26u32.to_le_bytes());
    tiff.extend_from_slice(&0u32.to_le_bytes());
    tiff.extend_from_slice(tiff_str);
    assert!(super::check_raster_metadata_checked("bad.tif", "tif", &tiff).unwrap().iter().any(|h| h.brand == "graphpad"));

    let xmp = b"<?xpacket?><x:xmpmeta>OriginPro</x:xmpmeta>";
    let mut webp = b"RIFF".to_vec();
    let xmp_chunk = [b"XMP ".as_slice(), &u32::try_from(xmp.len()).unwrap().to_le_bytes(), xmp, &[0; 1][..xmp.len() & 1]].concat();
    webp.extend_from_slice(&u32::try_from(4 + xmp_chunk.len()).unwrap().to_le_bytes());
    webp.extend_from_slice(b"WEBP");
    webp.extend_from_slice(&xmp_chunk);
    assert!(super::check_raster_metadata_checked("bad.webp", "webp", &webp).unwrap().iter().any(|h| h.brand == "originpro"));

    let ftyp = isobmff_box(b"ftyp", b"avif\x00\x00\x00\x00avif");
    let infe = isobmff_box(b"infe", b"\x02\x00\x00\x00\x00\x01\x00\x00mimeapplication/rdf+xml\x00");
    let mut iinf_body = vec![0, 0, 0, 0, 0, 1];
    iinf_body.extend_from_slice(&infe);
    let iinf = isobmff_box(b"iinf", &iinf_body);
    let avif_xmp = b"<x:xmpmeta>Minitab</x:xmpmeta>";
    let idat_header_and_body = isobmff_box(b"idat", avif_xmp);
    let mut iloc_body = vec![0, 0, 0, 0, 0x44, 0x00, 0, 1, 0, 1, 0, 0, 0, 1];
    iloc_body.extend_from_slice(&0u32.to_be_bytes());
    iloc_body.extend_from_slice(&u32::try_from(avif_xmp.len()).unwrap().to_be_bytes());
    let iloc = isobmff_box(b"iloc", &iloc_body);
    let avif = [ftyp, isobmff_box(b"meta", &[vec![0, 0, 0, 0], iinf, iloc, idat_header_and_body].concat())].concat();
    assert!(super::check_raster_metadata_checked("bad.avif", "avif", &avif).unwrap().iter().any(|h| h.brand == "minitab"));

    // 5. Polyglot / renamed image binary detected by magic in dist scan.
    let mut dist_poly = Vec::new();
    super::scan_brand_bytes_checked("app/renamed.bin", &bad_png_text, false, &mut dist_poly).unwrap();
    assert!(dist_poly.iter().any(|h| h.brand == "graphpad"), "{dist_poly:?}");

    // 6. SVG/HTML base64 + entity-encoded `data:image/` payloads (catch dirty, pass clean without false base64 hits, fail closed on corrupt).
    let clean_png_b64 = curvebook_platform::base64::encode(&ok_png);
    let dirty_png_b64 = curvebook_platform::base64::encode(&bad_png_text);
    assert!(check_html_metadata("page.html", &format!(r#"<img src="data:image/png;base64,{clean_png_b64}" alt="Figure">"#)).is_empty());
    assert!(check_html_metadata("page.html", &format!(r#"<img src="data:image/png;base64,{dirty_png_b64}">"#)).iter().any(|h| h.brand == "graphpad"));
    assert!(!check_html_metadata("page.html", r#"<img src="data:image/png;base64,!!!not-b64!!!">"#).is_empty());

    let svg_b64_dirty = "<svg xmlns=\"http://www.w3.org/2000/svg\"><image href=\"data&#58;image/svg+xml;base64,PHN2Zz48dGl0bGU+T3JpZ2luUHJvPC90aXRsZT48L3N2Zz4=\"/></svg>";
    assert!(super::check_svg_metadata_checked("e.svg", svg_b64_dirty).unwrap().iter().any(|h| h.brand == "originpro"));
    let svg_escaped_xml = "<svg><image href=\"data:image/svg+xml,&lt;svg&gt;&lt;title&gt;OriginPro&lt;/title&gt;&lt;/svg&gt;\"/></svg>";
    assert!(super::check_svg_metadata_checked("esc.svg", svg_escaped_xml).unwrap().iter().any(|h| h.brand == "originpro"));
    let svg_style_css = "<svg><!-- it's --><style>/* it's */ .a { background: url('data&#58;image/svg+xml;base64,PHN2Zz48dGl0bGU+T3JpZ2luUHJvPC90aXRsZT48L3N2Zz4='); }</style></svg>";
    assert!(super::check_svg_metadata_checked("css.svg", svg_style_css).unwrap().iter().any(|h| h.brand == "originpro"));
    assert!(super::check_svg_metadata_checked("bad.svg", "<svg><image href=\"data:image/png;base64,!!!\"/></svg>").is_err());

    // 7. MCP inline PNG base64 response.
    let bad_mcp = serde_json::json!({ "result": { "content": [{ "type": "image", "mimeType": "image/png", "data": dirty_png_b64 }] } });
    assert!(check_mcp_rpc_response("mcp", "tools/call", Some("export"), &bad_mcp).iter().any(|h| h.brand == "graphpad"));
    let ok_mcp = serde_json::json!({ "result": { "content": [{ "type": "image", "mimeType": "image/png", "data": clean_png_b64 }] } });
    assert!(check_mcp_rpc_response("mcp", "tools/call", Some("export"), &ok_mcp).is_empty());
}

#[test]
fn md_allows_crates_format_src_prism_path_and_rejects_bare_prism() {
    let mut ok_hits = Vec::new();
    super::scan_file_checked(
        "docs/audit/2026-12-03-ledger.md",
        "See [importer](https://github.com/HauserGroup/curvebook/blob/main/crates/format-archive/src/import.rs#L1).\n",
        &mut ok_hits,
    )
    .unwrap();
    assert!(ok_hits.is_empty(), "expected repo path crates/format-archive/src/ to be allowed, got {ok_hits:?}");

    let mut bad_hits = Vec::new();
    super::scan_file_checked("docs/audit/2026-12-03-ledger.md", "Do not mention bare prism here.\n", &mut bad_hits).unwrap();
    assert!(bad_hits.iter().any(|h| h.brand == "prism"), "bare prism must still be rejected, got {bad_hits:?}");
}

#[test]
fn avif_iloc_zero_size_extent_bomb_and_word_list_parity() {
    const { assert!(BRAND_WORDS.max_len <= 16 && SUITE_WORDS.max_len <= 16) };
    let hits: Vec<&str> = scan("docs/note.md", "craft-ui craft_fonts_dir graph_pad Origin-Pro\n").into_iter().map(|h| h.brand).collect();
    assert_eq!(hits, vec!["craft_fonts", "craft_fonts_dir", "craft-ui", "graphpad", "originpro"]);

    // CB-314: 4096 non-metadata items x 65535 zero-byte extents in a ~24 KiB `iloc` box must fail fast.
    let ftyp = isobmff_box(b"ftyp", b"avif\x00\x00\x00\x00avif");
    let infe = isobmff_box(b"infe", b"\x02\x00\x00\x00\x27\x0F\x00\x00mimeapplication/rdf+xml\x00"); // item_id=9999
    let iinf = isobmff_box(b"iinf", &[vec![0, 0, 0, 0, 0, 1], infe].concat());
    let mut iloc_body = vec![0, 0, 0, 0, 0x00, 0x00, 0x10, 0x00]; // ver=0, all sizes=0, item_count=4096
    for id in 1u16..=4096 {
        iloc_body.extend_from_slice(&id.to_be_bytes());
        iloc_body.extend_from_slice(&0u16.to_be_bytes()); // data_reference_index
        iloc_body.extend_from_slice(&u16::MAX.to_be_bytes()); // extent_count = 65535
    }
    let iloc = isobmff_box(b"iloc", &iloc_body);
    let avif = [ftyp, isobmff_box(b"meta", &[vec![0, 0, 0, 0], iinf, iloc].concat())].concat();
    let err = super::check_raster_metadata_checked("bomb.avif", "avif", &avif).unwrap_err();
    assert!(err.contains("extent_count"), "expected bounded extent_count error, got: {err}");
}

#[test]
fn checked_metadata_scanners_reject_corrupt_and_empty_payloads() {
    assert!(super::check_pdf_metadata_checked("empty.pdf", b"").is_err());
    assert!(super::check_pdf_metadata_checked("corrupt.pdf", b"not a pdf payload").is_err());
    assert!(super::check_svg_metadata_checked("empty.svg", "").is_err());
    assert!(super::check_svg_metadata_checked("plain.svg", "not markup").is_err());
    assert!(super::check_html_metadata_checked("empty.html", "   ").is_err());
    assert!(super::check_html_metadata_checked("plain.html", "not markup").is_err());
    assert!(super::check_html_metadata_checked("ok.html", "<html><head><title>CurveBook</title></head></html>").unwrap().is_empty());
}

#[test]
fn hardcoded_allowlist_paths_exist_in_repo() {
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("xtask lives under workspace root");
    for rel in SELF_SCANNER_PATHS.split_ascii_whitespace() {
        assert!(repo_root.join(rel).is_file(), "SELF_SCANNER_PATHS entry missing on disk: {rel}");
    }
    for rel in [INTEROP_CORPUS_ALLOWLIST_FILE, PZFX_EXPORT_ALLOWLIST_FILE, HOMEPAGE_HTML_PATH, COMPARISON_HTML_PATH, PRISM_EXPORT_ALLOWLIST_FILE] {
        assert!(repo_root.join(rel).is_file(), "hardcoded brands allowlist path missing on disk: {rel}");
    }
}

fn gzip_compress_test(data: &[u8]) -> Vec<u8> {
    use std::io::Write as _;
    let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    enc.write_all(data).unwrap();
    enc.finish().unwrap()
}

#[test]
fn binary_isobmff_8byte_iloc_nested_boxes_and_doc_dispatch() {
    let (minitab_a, minitab_b) = ("Mini", "tab");
    let origin = ["Origin", "Pro"].concat();
    let gp = ["Graph", "Pad"].concat();
    let systat = ["Sys", "tat"].concat();

    // 1. AVIF `iloc` with 8-byte base_offset, extent_offset, and extent_length across two extents
    //    (exercises `read_be_uint` 8-byte arm and `*pos += 8` advancement).
    let ftyp = isobmff_box(b"ftyp", b"avif\x00\x00\x00\x00avif");
    let infe = isobmff_box(b"infe", b"\x02\x00\x00\x00\x00\x01\x00\x00mimeapplication/rdf+xml\x00");
    let iinf = isobmff_box(b"iinf", &[vec![0, 0, 0, 0, 0, 1], infe].concat());
    let idat_payload = format!("XX{minitab_a}YY{minitab_b}");
    let idat = isobmff_box(b"idat", idat_payload.as_bytes());
    let mut iloc_body = vec![1, 0, 0, 0, 0x88, 0x80, 0, 1, 0, 1, 0, 1, 0, 0]; // ver=1, off=8, len=8, base=8, idx=0, item_count=1, item_id=1, method=1 (idat), dri=0
    iloc_body.extend_from_slice(&1u64.to_be_bytes()); // base_offset = 1
    iloc_body.extend_from_slice(&2u16.to_be_bytes()); // extent_count = 2
    // Extent 1: offset 1 (abs 2) -> "Mini" (4 bytes); Extent 2: offset 7 (abs 8) -> "tab" (3 bytes).
    iloc_body.extend_from_slice(&1u64.to_be_bytes());
    iloc_body.extend_from_slice(&4u64.to_be_bytes());
    iloc_body.extend_from_slice(&7u64.to_be_bytes());
    iloc_body.extend_from_slice(&3u64.to_be_bytes());
    let iloc = isobmff_box(b"iloc", &iloc_body);
    let avif8 = [ftyp.clone(), isobmff_box(b"meta", &[vec![0, 0, 0, 0], iinf, iloc, idat].concat())].concat();
    let hits8 = super::check_raster_metadata_checked("u64.avif", "avif", &avif8).unwrap();
    assert!(hits8.iter().any(|h| h.brand == "minitab"), "8-byte iloc must reassemble extents: {hits8:?}");

    // Also exercise 4-byte `read_be_uint` across two extents so `+= 4` is verified.
    let mut iloc4_body = vec![1, 0, 0, 0, 0x44, 0x40, 0, 1, 0, 1, 0, 1, 0, 0];
    iloc4_body.extend_from_slice(&1u32.to_be_bytes());
    iloc4_body.extend_from_slice(&2u16.to_be_bytes());
    iloc4_body.extend_from_slice(&1u32.to_be_bytes());
    iloc4_body.extend_from_slice(&4u32.to_be_bytes());
    iloc4_body.extend_from_slice(&7u32.to_be_bytes());
    iloc4_body.extend_from_slice(&3u32.to_be_bytes());
    let infe4 = isobmff_box(b"infe", b"\x02\x00\x00\x00\x00\x01\x00\x00mimeapplication/rdf+xml\x00");
    let iinf4 = isobmff_box(b"iinf", &[vec![0, 0, 0, 0, 0, 1], infe4].concat());
    let idat4 = isobmff_box(b"idat", idat_payload.as_bytes());
    let avif4 = [ftyp.clone(), isobmff_box(b"meta", &[vec![0, 0, 0, 0], iinf4, isobmff_box(b"iloc", &iloc4_body), idat4].concat())].concat();
    assert!(super::check_raster_metadata_checked("u32.avif", "avif", &avif4).unwrap().iter().any(|h| h.brand == "minitab"));

    // Empty `iinf` with corrupt `iloc` must skip `scan_iloc_metadata_items`.
    let empty_iinf_avif = [ftyp.clone(), isobmff_box(b"meta", &[vec![0, 0, 0, 0], isobmff_box(b"iloc", b"\x00")].concat())].concat();
    assert!(super::check_raster_metadata_checked("empty-iinf.avif", "avif", &empty_iinf_avif).unwrap().is_empty());

    // 2. `scan_isobmff_boxes`: nested container boxes (`udta` -> `ilst` -> `iprp` -> `ipco`),
    //    `box_idx = idx + 1`, and depth limit (`depth >= 4` stops recursion).
    let data_box = isobmff_box(b"data", origin.as_bytes());
    let dummy_box = isobmff_box(b"free", b"ok");
    let nested_ok =
        [ftyp.clone(), isobmff_box(b"udta", &isobmff_box(b"ilst", &isobmff_box(b"iprp", &[dummy_box.clone(), data_box.clone()].concat())))].concat();
    let nested_hits = super::check_raster_metadata_checked("nested.avif", "avif", &nested_ok).unwrap();
    assert!(nested_hits.iter().any(|h| h.brand == "originpro" && h.line == 2), "nested udta/ilst/iprp box_idx=2: {nested_hits:?}");

    // Depth 4 (`udta` -> `ilst` -> `iprp` -> `ipco` -> `data`) must stop at depth >= 4.
    let too_deep = [ftyp.clone(), isobmff_box(b"udta", &isobmff_box(b"ilst", &isobmff_box(b"iprp", &isobmff_box(b"ipco", &data_box))))].concat();
    assert!(super::check_raster_metadata_checked("deep.avif", "avif", &too_deep).unwrap().is_empty());

    // Depth 4 via `meta` (`meta` -> `udta` -> `ilst` -> `ipco` -> `data`) also stops at depth >= 4.
    let meta_deep = [
        ftyp.clone(),
        isobmff_box(b"meta", &[vec![0, 0, 0, 0], isobmff_box(b"udta", &isobmff_box(b"ilst", &isobmff_box(b"ipco", &data_box)))].concat()),
    ]
    .concat();
    assert!(super::check_raster_metadata_checked("meta-deep.avif", "avif", &meta_deep).unwrap().is_empty());

    // 3. `try_scan_doc_binary_metadata`: dispatch for every supported extension + fail-closed + guards.
    let bad_png = build_test_png_with_chunk(b"tEXt", format!("Software\x00{gp}").as_bytes());
    let mut bad_ico = vec![0, 0, 1, 0, 1, 0, 16, 16, 0, 0, 1, 0, 32, 0];
    bad_ico.extend_from_slice(&u32::try_from(bad_png.len()).unwrap().to_le_bytes());
    bad_ico.extend_from_slice(&22u32.to_le_bytes());
    bad_ico.extend_from_slice(&bad_png);

    let icns_body = icns_chunk(b"info", origin.as_bytes());
    let mut bad_icns = b"icns".to_vec();
    bad_icns.extend_from_slice(&u32::try_from(8 + icns_body.len()).unwrap().to_be_bytes());
    bad_icns.extend_from_slice(&icns_body);

    let bad_gif = [b"GIF89a\x01\x00\x01\x00\x00\x00\x00\x21\xFE\x06".as_slice(), systat.as_bytes(), b"\x00\x3B"].concat();

    let com = ["JM", "P Plot"].concat();
    let mut bad_jpg = vec![0xFF, 0xD8, 0xFF, 0xFE];
    bad_jpg.extend_from_slice(&u16::try_from(2 + com.len()).unwrap().to_be_bytes());
    bad_jpg.extend_from_slice(com.as_bytes());
    bad_jpg.extend_from_slice(&[0xFF, 0xD9]);

    let bad_pdf = format!("%PDF-1.4\n<< /Creator ({gp}) >>\n").into_bytes();
    let bad_svgz = gzip_compress_test(format!("<svg><title>{origin}</title></svg>").as_bytes());

    for (path, ext, bytes, expected_brand) in [
        ("a.png", "png", bad_png.as_slice(), "graphpad"),
        ("a.ico", "ico", bad_ico.as_slice(), "graphpad"),
        ("a.icns", "icns", bad_icns.as_slice(), "originpro"),
        ("a.gif", "gif", bad_gif.as_slice(), "systat"),
        ("a.jpg", "jpg", bad_jpg.as_slice(), "jmp"),
        ("a.avif", "avif", avif8.as_slice(), "minitab"),
        ("a.pdf", "pdf", bad_pdf.as_slice(), "graphpad"),
        ("a.svgz", "svgz", bad_svgz.as_slice(), "originpro"),
    ] {
        let mut hits = Vec::new();
        let handled = try_scan_doc_binary_metadata(path, ext, bytes, true, &mut hits).unwrap();
        assert!(handled, "{path} must be handled");
        assert!(hits.iter().any(|h| h.brand == expected_brand), "{path} expected {expected_brand}, got {hits:?}");
    }

    // Corrupt known-ext payload with no matching magic must still match line 618 and fail closed.
    let mut hits = Vec::new();
    assert!(try_scan_doc_binary_metadata("corrupt.ico", "ico", b"not-an-ico", true, &mut hits).is_err());

    // Non-binary unknown ext returns Ok(false) (kills ds_store guard -> true and svgz && -> ||).
    let mut hits = Vec::new();
    assert!(!try_scan_doc_binary_metadata("plain.txt", "txt", b"hello world", true, &mut hits).unwrap());
    assert!(!try_scan_doc_binary_metadata("plain.txt", "txt", &bad_svgz, true, &mut hits).unwrap());
    assert!(!try_scan_doc_binary_metadata("plain.bmp", "bmp", b"BM\x00\x00", true, &mut hits).unwrap());
    assert!(try_scan_doc_binary_metadata("poly.bmp", "bmp", &bad_svgz, true, &mut hits).unwrap());
    assert!(hits.iter().any(|h| h.brand == "originpro"));
}

#[test]
fn manifest_json_visits_arrays_objects_and_indices() {
    let origin = ["Origin", "Pro"].concat();
    let gp = ["Graph", "Pad"].concat();
    let minitab = ["Mini", "tab"].concat();

    // Array element at index 1 must be scanned with 1-based line = 2.
    let arr_json = format!(r#"{{"items":["clean","{origin}"]}}"#);
    assert_eq!(check_manifest_metadata("m.json", &arr_json), vec![hit("m.json", 2, "originpro")]);

    // Object keys and values at indices 1 and 2 must use 1-based lines 2 and 3.
    let obj_json = format!(r#"{{"a_ok":"clean","b_{gp}":"clean","c_ok":"{minitab}"}}"#);
    assert_eq!(check_manifest_metadata("m.json", &obj_json), vec![hit("m.json", 2, "graphpad"), hit("m.json", 3, "minitab")]);
}

#[test]
fn is_import_export_prism_literal_allowlist_and_rejection_guards() {
    let p = ["pri", "sm"].concat();
    let p_cap = ["Pri", "sm"].concat();
    let src_path = "crates/format/src/util.rs";

    // Allowed bare lowercase format-id contexts.
    for (path, code) in [
        (src_path, format!("let _ = match x {{ Some(\"{p}\") => 1, _ => 0 }};\n")),
        (src_path, format!("let _ = match x {{ \"other\" | \"{p}\" => 1, _ => 0 }};\n")),
        (src_path, format!("let _ = match x {{ \"{p}\" | \"other\" => 1, _ => 0 }};\n")),
        (src_path, format!("let _ = matches!(e, \"other\" | \"{p}\");\n")),
        (src_path, format!("let _ = (\"pzfx\" | \"{p}\");\n")),
        (src_path, format!("let _ = (\"{p}\" | \"pzfx\");\n")),
        (src_path, format!("let _ = ext == \"{p}\";\n")),
        (src_path, format!("let _ = ext != \"{p}\";\n")),
        (src_path, format!("let _ = obj[\"format\"] == \"{p}\";\n")),
        (src_path, format!("let _ = obj[\"id\"] == \"{p}\";\n")),
        (src_path, format!("let _ = [\"pzfx\", \"{p}\"];\n")),
        (src_path, format!("let _ = [\"{p}\", \"pzfx\"];\n")),
        (src_path, format!("let extensions = [\"{p}\"];\n")),
        (src_path, format!("let _ = importer_by_format(\"{p}\");\n")),
        (src_path, format!("let _ = v[\"format\"].eq(Some(\"{p}\"));\n")),
        (src_path, format!("let _ = v[\"format\"] && y == \"{p}\";\n")),
        ("crates/format/src/registry.rs", format!("const _: &str = \"FormatDescriptor\";\nconst X: S = S {{ id: \"{p}\" }};\n")),
        ("tests/format_check.rs", format!("assert_eq!(x.id, \"{p}\");\n")),
        ("crates/format/tests/check.rs", format!("assert_eq!(x.id, \"{p}\");\n")),
        ("tests/format_check.rs", format!("let _ = unique_temp_path(\"{p}\");\n")),
        ("tests/format_check.rs", format!("let _ = TempDir::new(\"{p}\");\n")),
        ("tests/format_check.rs", format!("let _ = helper(\"{p}\", \"a.{p}\");\n")),
        ("tests/format_check.rs", format!("assert_eq!(v[\"format\"], \"{p}\");\n")),
    ] {
        let hits = scan(path, &code);
        assert!(hits.is_empty(), "expected allowed prism literal in {path} `{code}`, got {hits:?}");
    }

    // Disallowed contexts: each flips a single guard condition.
    for (path, code) in [
        (src_path, format!("let _ = importer_by_format(\"{p_cap}\");\n")),
        (src_path, format!("let _ = ([\"pzfx\"], \"{p}\", [\"csv\"]);\n")),
        (src_path, format!("let _ = ([\"pzfx\"], \"{p}\"]);\n")),
        (src_path, format!("let _ = [\"{p}\", [\"csv\"]];\n")),
        (src_path, format!("let _ = [\"other\", \"{p}\"];\n")),
        (src_path, format!("let _ = importer_by_format(label(\"{p}\"));\n")),
        (src_path, format!("let _ = importer_by_format_label: \"{p}\";\n")),
        (src_path, format!("let _ = Some(\"{p}\");\n")),
        (src_path, format!("let _ = match x {{ Foo(\"{p}\") => 1, _ => 0 }};\n")),
        (src_path, format!("let _ = \"a\" | \"{p}\";\n")),
        (src_path, format!("let _ = match x {{ \"{p}\" => 1, _ => 0 }};\n")),
        (src_path, format!("let _ = brand == \"{p}\";\n")),
        (src_path, format!("let _ = ext + \"{p}\";\n")),
        (src_path, format!("let _ = v[\"format\"].eq(\"{p}\");\n")),
        ("crates/format/src/other.rs", format!("const _: &str = \"FormatDescriptor\";\nconst X: S = S {{ id: \"{p}\" }};\n")),
        ("crates/format/src/registry.rs", format!("const _: &str = \"FormatDescriptor\";\nconst X: S = S {{ name: \"{p}\" }};\n")),
        ("crates/format/src/registry.rs", format!("const X: S = S {{ id: \"{p}\" }};\n")),
        (src_path, format!("assert_eq!(x.id, \"{p}\");\n")),
        ("tests/format_check.rs", format!("let _ = \"{p}\";\n")),
        ("tests/format_check.rs", format!("let _ = helper(\"{p}\");\n")),
        ("tests/format_check.rs", format!("let _ = \"{p}\" + \"a.{p}\";\n")),
        ("tests/format_check.rs", format!("assert_eq!(v, \"{p}\");\n")),
        ("tests/format_check.rs", format!("let _ = v[\"format\"].push(\"{p}\");\n")),
    ] {
        let hits = scan(path, &code);
        assert!(hits.iter().any(|h| h.brand == "prism"), "expected rejection in {path} `{code}`, got {hits:?}");
    }
}

#[test]
fn mcp_leaf_string_guards_allow_canonical_and_reject_spoofed_contexts() {
    let p = ["pri", "sm"].concat();
    let origin = ["Origin", "Pro"].concat();
    let import_tool = format!("table_import_{p}");
    let export_tool = format!("project_export_{p}");
    let import_cmd = format!("table.import{}", ["Pri", "sm"].concat());
    let export_cmd = format!("project.export{}", ["Pri", "sm"].concat());

    let run_leaf = |method: &str, called_tool: Option<&str>, entry_tool: Option<&str>, ptr: &str, val: &serde_json::Value| {
        let mut hits = Vec::new();
        super::scan_mcp_json_value(McpScanCtx { source: "mcp", method, called_tool, entry_tool }, ptr, val, &mut hits);
        hits
    };

    // 1. Nested JSON and SVG inside `/text` for `tools/call` and `resources/read`.
    let nested_cmd_json = serde_json::json!(format!(r#"{{"command_id":"{import_cmd}"}}"#));
    assert!(run_leaf("tools/call", Some("command_list"), None, "/result/content/0/text", &nested_cmd_json).is_empty());
    assert!(!run_leaf("tools/call", Some("command_list"), None, "/result/content/0/other", &nested_cmd_json).is_empty());

    let json_string_scalar = serde_json::json!(format!(r#""{origin}""#));
    let scalar_hits = run_leaf("tools/call", Some("command_list"), None, "/result/content/0/text", &json_string_scalar);
    assert_eq!(scalar_hits, vec![hit("mcp:/result/content/0/text", 1, "originpro")]);

    let optical_svg = serde_json::json!(format!("<svg><title>optical {p}</title></svg>"));
    assert!(run_leaf("tools/call", Some("export"), None, "/result/content/0/text", &optical_svg).is_empty());
    assert!(!run_leaf("tools/list", Some("export"), None, "/result/text", &optical_svg).is_empty());
    assert!(!run_leaf("tools/call", Some("other"), None, "/result/content/0/text", &optical_svg).is_empty());
    assert!(!run_leaf("tools/call", Some("export"), None, "/result/content/0/other", &optical_svg).is_empty());
    assert!(!run_leaf("tools/call", Some("export"), None, "/result/content/0/text", &serde_json::json!(format!("plain optical {p}"))).is_empty());

    // 2. Tool name allowlist (`table_import_prism` | `project_export_prism`) & `top_field` validation.
    let imp_val = serde_json::json!(import_tool);
    let exp_val = serde_json::json!(export_tool);
    assert!(run_leaf("tools/list", None, Some(&import_tool), "/result/tools/0/name", &imp_val).is_empty());
    assert!(run_leaf("tools/call", Some("list_toolsets"), None, "/result/0/name", &imp_val).is_empty());
    assert!(run_leaf("tools/call", Some("command_list"), None, "/result/0/mcp_tool", &exp_val).is_empty());

    for (method, called, entry, ptr, val) in [
        ("tools/list", None, Some(import_tool.as_str()), "/result/tools//name", &imp_val),
        ("tools/list", None, Some(import_tool.as_str()), "/result/tools/abc/name", &imp_val),
        ("tools/list", None, Some(import_tool.as_str()), "/result/tools/0/title", &imp_val),
        ("tools/list", None, Some("other"), "/result/tools/0/name", &imp_val),
        ("resources/read", None, Some(import_tool.as_str()), "/result/tools/0/name", &imp_val),
        ("tools/list", None, Some("other"), "/result/tools/0/name", &serde_json::json!(p)),
        ("tools/call", Some("export"), None, "/result/0/name", &imp_val),
        ("tools/call", Some("list_toolsets"), None, "/result/0/other", &imp_val),
        ("resources/read", Some("list_toolsets"), None, "/result/0/name", &imp_val),
    ] {
        let hits = run_leaf(method, called, entry, ptr, val);
        assert!(hits.iter().any(|h| h.brand == "prism"), "expected rejection for {method} {ptr}: {hits:?}");
    }

    // 3. `AllowExactBarePrism` format enum allowlist.
    let bare_p = serde_json::json!(p);
    let enum_ptr = "/result/tools/0/inputSchema/properties/format/enum/0";
    assert!(run_leaf("tools/list", None, Some("open_file"), enum_ptr, &bare_p).is_empty());
    for (method, entry, ptr, val) in [
        ("tools/call", Some("open_file"), enum_ptr, &bare_p),
        ("tools/list", Some("other"), enum_ptr, &bare_p),
        ("tools/list", Some("open_file"), "/result/tools/0/description", &bare_p),
        ("tools/list", Some("open_file"), enum_ptr, &serde_json::json!(format!("my {p}"))),
    ] {
        let hits = run_leaf(method, None, entry, ptr, val);
        assert!(hits.iter().any(|h| h.brand == "prism"), "expected enum rejection for {method} {ptr}: {hits:?}");
    }

    // 4. `UiTextRun { cmd_id: true }` for tool descriptions and command/widget IDs.
    let imp_cmd_val = serde_json::json!(import_cmd);
    let prefixed_imp = serde_json::json!(format!("cmd.{import_cmd}"));
    let prefixed_exp = serde_json::json!(format!("btn.{export_cmd}"));
    assert!(run_leaf("tools/list", None, Some(&import_tool), "/result/tools/0/description", &imp_cmd_val).is_empty());
    assert!(run_leaf("tools/call", Some("list_toolsets"), None, "/result/0/command_id", &imp_cmd_val).is_empty());
    assert!(run_leaf("tools/call", Some("command_list"), None, "/result/0/id", &prefixed_imp).is_empty());
    assert!(run_leaf("tools/call", Some("ui_inspect"), None, "/result/0/widget_id", &prefixed_exp).is_empty());

    let bad_cmd = serde_json::json!(format!("x.import{}", ["Pri", "sm"].concat()));
    for (method, called, entry, ptr, val) in [
        ("resources/read", None, Some(import_tool.as_str()), "/result/tools/0/description", &imp_cmd_val),
        ("tools/list", None, Some("open_file"), "/result/tools/0/description", &imp_cmd_val),
        ("tools/list", None, Some(import_tool.as_str()), "/result/tools/0/title", &imp_cmd_val),
        ("resources/read", Some("command_list"), None, "/result/0/command_id", &imp_cmd_val),
        ("tools/call", Some("export"), None, "/result/0/command_id", &imp_cmd_val),
        ("tools/call", Some("command_list"), None, "/result/0/other", &imp_cmd_val),
        ("tools/call", Some("command_list"), None, "/result/0/command_id", &bad_cmd),
    ] {
        let hits = run_leaf(method, called, entry, ptr, val);
        assert!(hits.iter().any(|h| h.brand == "prism"), "expected cmd_id rejection for {method} {ptr}: {hits:?}");
    }
}

#[test]
fn hv210_check_tiff_metadata_fails_closed_on_bigtiff_truncated_and_oversized_ifd() {
    let mut hits = Vec::new();
    // 1. BigTIFF (0x2B) fails closed.
    let err_big =
        super::scan_brand_bytes_checked("big.tif", b"II\x2B\x00\x08\x00\x00\x00\x10\x00\x00\x00\x00\x00\x00\x00", false, &mut hits).unwrap_err();
    assert!(err_big.contains("BigTIFF"), "{err_big}");

    // 2. 4-7 byte truncated Classic TIFF fails closed.
    let err_trunc = super::scan_brand_bytes_checked("short.tif", b"II\x2A\x00\x08\x00", false, &mut hits).unwrap_err();
    assert!(err_trunc.contains("truncated TIFF header"), "{err_trunc}");

    // 3. IFD entry count exceeding 256 fails closed instead of silently truncating.
    let mut over_entries = Vec::new();
    over_entries.extend_from_slice(b"II\x2A\x00");
    over_entries.extend_from_slice(&8u32.to_le_bytes()); // IFD at offset 8
    over_entries.extend_from_slice(&257u16.to_le_bytes()); // 257 entries > 256 cap
    let err_cnt = super::scan_brand_bytes_checked("many.tif", &over_entries, false, &mut hits).unwrap_err();
    assert!(err_cnt.contains("exceeds cap 256"), "{err_cnt}");

    // 4. Truncated IFD body fails closed.
    let mut trunc_ifd = Vec::new();
    trunc_ifd.extend_from_slice(b"II\x2A\x00");
    trunc_ifd.extend_from_slice(&8u32.to_le_bytes());
    trunc_ifd.extend_from_slice(&1u16.to_le_bytes());
    trunc_ifd.extend_from_slice(&[0u8; 4]); // fewer than 12 + 4 bytes
    let err_body = super::scan_brand_bytes_checked("trunc_ifd.tif", &trunc_ifd, false, &mut hits).unwrap_err();
    assert!(err_body.contains("truncated TIFF IFD"), "{err_body}");
}
