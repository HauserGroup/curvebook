use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use super::super::sitemap::GeneratedSite;
use super::super::template::{PageSpec, STRICT_CSP, STRICT_CSP_NO_FORMS, SiteMeta, render_page};
use super::coverage::{
    check_analysis_coverage, check_axis_scale_prose_sync, check_cli_prose_sync, check_mcp_prose_sync, check_preference_keys_prose_sync,
};
use super::html_audit::{PageFacts, audit_single_html, check_exclusions, check_unrendered_markup, verify_target_with_cache};
use super::readability::{
    check_audience_banner, compute_guide_readability_stats, compute_html_readability_stats, enforce_tier1_ceilings, find_forbidden_guide_id,
};
use super::*;
use crate::scan_util::test_support::TestDir;

fn test_meta() -> SiteMeta {
    SiteMeta {
        version_label: "v0.1.0-test".into(),
        commit_sha: Some("0123456789abcdef0123456789abcdef01234567".into()),
        release_date: Some("2026-11-18".into()),
        is_release_snapshot: false,
        is_tagged_release: false,
    }
}
fn render_test_page(rel_path: &str, title: &str, body_html: &str) -> String {
    let meta = test_meta();
    render_page(&PageSpec {
        title,
        description: title,
        rel_path,
        section_title: "Concepts",
        section_rel_path: None,
        nav_group: Some(super::super::sitemap::NavGroup::Reference),
        active_section_id: Some("concepts"),
        sidebar_groups: &[],
        h1: title,
        toc_headings: &[],
        body_html,
        body_has_h1: false,
        prev: None,
        next: None,
        meta: &meta,
    })
}

#[test]
fn html_csp_uri_obfuscation_and_links() {
    let good = render_test_page("index.html", "Test", "<p>Clean body.</p>");
    assert!(audit_single_html("index.html", &good).is_ok());
    for bad in [
        "<script>alert(1)</script>",
        "<script/src=\"https://evil.example/x.js\"></script>",
        "<form action=\"/x\"></form>",
        "<div style=\"color:red\">x</div>",
        "<p onclick=\"x()\">x</p>",
        "<link rel=\"stylesheet\" href=\"https://evil.example/a.css\">",
        "<img src=\"https://evil.example/a.png\" alt=\"\">",
        "<a href=\"&#x6a;avascript:alert(1)\">x</a>",
        "<a href=\" java\tscript:alert(1)\">x</a>",
        "<meta http-equiv=\"refresh\" content=\"0; url=https://evil.example/\">",
        "<meta http-equiv=\"refresh\" content=\"0; url=index.html\">",
        "<meta http-equiv=\"REFRESH\" content=\"0\">",
        "<a title=\"unclosed><script>x()</script>",
        "<!-- unclosed <script>x()</script>",
        "<p title=x\"><script>alert(1)</script><b z=1\">",
        "<!--><script>alert(1)</script><!-- -->",
        "<title><!--</title><script>alert(1)</script><!-- -->",
        "<p>Raw \\frac{1}{2}</p>",
        "<p>[!CAUTION] oops</p>",
    ] {
        assert!(audit_single_html("bad.html", &good.replace("<p>Clean body.</p>", bad)).is_err(), "{bad}");
    }
    assert!(audit_single_html("ok.html", &good.replace("<p>Clean body.</p>", "<p><code>\\frac{1}{2}</code> <code>[!NOTE]</code></p>")).is_ok());
    for f in ["ROADMAP.html", "contribute/agents.html"] {
        assert!(
            check_exclusions(&GeneratedSite {
                html_pages: BTreeMap::from([(f.into(), "<h1>x</h1>".into())]),
                expected_coverage: Default::default(),
                meta: test_meta()
            })
            .is_err()
        );
    }
    let (pa, pb) =
        (render_test_page("a.html", "A", "<p><a href=\"b.html#missing\">x</a></p>"), render_test_page("b.html", "B", "<h2 id=\"ok\">Ok</h2>"));
    let facts =
        BTreeMap::from([("a.html".into(), audit_single_html("a.html", &pa).unwrap()), ("b.html".into(), audit_single_html("b.html", &pb).unwrap())]);
    let mut cache = BTreeMap::new();
    assert!(verify_target_with_cache(Path::new("."), Path::new("."), false, &facts, "a.html", "b.html#missing", &mut cache).is_err());
    assert!(verify_target_with_cache(Path::new("."), Path::new("."), false, &facts, "a.html", "b.html#ok", &mut cache).is_ok());
    assert!(verify_target_with_cache(Path::new("."), Path::new("."), false, &facts, "a.html", "/privacy.html", &mut cache).is_err());
    assert!(verify_target_with_cache(Path::new("."), Path::new("."), false, &facts, "a.html", "#", &mut cache).is_ok());
}

#[test]
fn search_form_is_the_only_allowed_form() {
    let form = super::super::template::SEARCH_FORM_HTML;
    let good = render_test_page("index.html", "Test", "<p>Clean body.</p>");
    let with = |html: &str| good.replace("<p>Clean body.</p>", html);
    assert!(audit_single_html("ok.html", &with(form)).is_ok());
    // Historical release snapshots without a search form may carry the stricter `form-action 'none'` CSP,
    // but a page that renders a search `<form>` must use `STRICT_CSP`.
    let legacy_no_forms = good.replace(STRICT_CSP, STRICT_CSP_NO_FORMS);
    assert!(audit_single_html("v0.1/index.html", &legacy_no_forms).is_ok());
    assert!(audit_single_html("v0.1/bad.html", &legacy_no_forms.replace("<p>Clean body.</p>", form)).unwrap_err().contains("conflicts with search"));
    let published = super::super::template::render_manual_versions_index("latest", "v0.1.0", &[]);
    assert_eq!(published.matches("<form ").count(), 1);
    assert!(audit_single_html("manual/index.html", &published).is_ok());
    assert!(audit_single_html("bad.html", &with(&format!("{form}{form}"))).unwrap_err().contains("more than one"));
    let action = "action=\"https://search.curvebook.org/search\"";
    for bad in [
        form.replace(action, "action=\"https://evil.example/search\""),
        form.replace(action, "action=\"/search\""),
        form.replace(action, "action=\"https://search.curvebook.org/search?x=1\""),
        form.replace("method=\"get\"", "method=\"post\""),
        form.replace("<form ", "<form target=\"_blank\" "),
        form.replace("<form ", "<form autocomplete=\"off\" "),
        form.replace(" role=\"search\"", ""),
        form.replace("class=\"site-search\"", "class=\"other\""),
        form.replace("<button type=\"submit\">", "<button type=\"submit\" formaction=\"https://evil.example/\">"),
        form.replace("<button type=\"submit\">", "<button type=\"submit\" formaction=\"index.html\">"),
        form.replace("<button type=\"submit\">", "<button type=\"submit\" formmethod=\"post\">"),
        form.replace("<button type=\"submit\">", "<button type=\"submit\" formtarget=\"_blank\">"),
        form.replace("<button type=\"submit\">", "<button type=\"submit\" formenctype=\"text/plain\">"),
        form.replace("<input ", "<input src=\"https://evil.example/a.png\" "),
        format!("{form}<link rel=\"stylesheet\" href=\"https://search.curvebook.org/a.css\">"),
        format!("{form}<script>x()</script>"),
        "<form action=\"https://search.curvebook.org/search\"></form>".to_owned(),
    ] {
        assert!(audit_single_html("bad.html", &with(&bad)).is_err(), "{bad}");
    }
}

#[test]
fn snapshots_and_readability() {
    let dir = TestDir::new("docs-snap-root");
    let rel_manifest = "{\"version\":\"0.1.0\",\"source\":\"release\",\"commit\":\"0123456789abcdef0123456789abcdef01234567\"}\n";
    let ws_manifest = "{\"version\":\"0.1.0\",\"source\":\"workspace\",\"commit\":\"fedcba9876543210fedcba9876543210fedcba98\"}\n";
    let minimal_snap = format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"description\" content=\"Snap desc\"><meta name=\"referrer\" content=\"no-referrer\"><meta http-equiv=\"Content-Security-Policy\" content=\"{STRICT_CSP_NO_FORMS}\"><title>Snap</title><link rel=\"stylesheet\" href=\"../../site.css\"></head><body><a class=\"skip-link\" href=\"#main\">Skip</a><main id=\"main\"><h1>Snap</h1><a href=\"#\">Top</a></main></body></html>"
    );
    let dev_latest = minimal_snap.replace(STRICT_CSP_NO_FORMS, STRICT_CSP).replace("<h1>Snap</h1>", "<h1>Development build</h1>");
    let index_ok = super::super::template::render_manual_versions_index(
        "latest",
        "main — development build",
        &[super::super::template::ManualSnapshotEntry { dir: String::from("v0.1"), label: String::from("v0.1 — v0.1.0") }],
    );
    dir.write("docs/site.css", "body{}\n");
    dir.write_bytes("docs/images/curvebook.png", b"png");
    for (rel, body) in [
        ("target/docs-manual/v0.1/manifest.json", rel_manifest),
        ("target/docs-manual/v0.1/index.html", &minimal_snap),
        ("target/docs-manual/latest/manifest.json", ws_manifest),
        ("target/docs-manual/latest/index.html", &dev_latest),
        ("target/docs-manual/index.html", &index_ok),
    ] {
        dir.write(rel, body);
    }
    let manual = dir.join("target/docs-manual");
    assert!(check_no_committed_manual_html(dir.path()).is_ok() && check_manual_snapshots(dir.path(), &manual).is_ok());
    dir.write(
        "target/docs-manual/index.html",
        &index_ok.replace("</head>", "<meta http-equiv=\"refresh\" content=\"0; url=latest/index.html\"></head>"),
    );
    assert!(check_manual_snapshots(dir.path(), &manual).unwrap_err().contains("refresh"));
    dir.write("target/docs-manual/index.html", &index_ok.replace("href=\"v0.1/index.html\"", "href=\"latest/index.html\""));
    assert!(check_manual_snapshots(dir.path(), &manual).unwrap_err().contains("v0.1/index.html"));
    dir.write("target/docs-manual/index.html", &index_ok);
    dir.write("docs/manual/latest/index.html", "<html></html>");
    assert!(check_no_committed_manual_html(dir.path()).is_err());
    assert_eq!(
        (find_forbidden_guide_id("Added in R12.11 and QOL-7."), find_forbidden_guide_id("Fitted $R^2$ with R 4.5.2.")),
        (Some("R12.11"), None)
    );
    assert_eq!(compute_guide_readability_stats("# H\n\nUse `a.rs`.\n```rust\n// b.rs\n```\n| `c.rs` |\n").2, 2);
    let html_ok = "<main><!-- R12.8 ok --><h1>Title</h1><p>Short plain sentence. Another clear line.</p><pre><code>a.rs</code></pre></main>";
    let s = compute_html_readability_stats(html_ok);
    assert!(s.words == 6 && s.avg_sentence <= 4.0 && s.code_per_100w == 0.0 && s.rs_refs == 0 && s.forbidden_id.is_none());
    assert_eq!(compute_html_readability_stats("<header>R12.8</header><main><p>Ok.</p></main>").forbidden_id.as_deref(), Some("R12.8"));
    assert_eq!(compute_html_readability_stats("<main><h1>R12.8</h1></main><footer>foo.rs</footer>").forbidden_id.as_deref(), Some("R12.8"));
    assert_eq!(compute_html_readability_stats("<main><table><td>foo.rs</td></table></main>").rs_refs, 1);
    assert_eq!(compute_html_readability_stats("<main><p>Ok.</p>R12.8").forbidden_id.as_deref(), Some("R12.8"));
    let mut tier_v = Vec::new();
    enforce_tier1_ceilings("docs/open-pzfx-files.html", Some(1200), 25.0, 12.0, 1, "docs/pzfx-format-specification.html", &mut tier_v);
    check_audience_banner("docs/a.md", "# Title\n\n<!-- Audience: Tier 1 Scientist Guide (tutorial) -->\n", true, &mut tier_v);
    check_audience_banner("docs/b.md", "# Title\n\nNo banner\n", false, &mut tier_v);
    check_audience_banner("docs/c.md", "# Title\n\n<!-- Audience: Tier 1 Scientist Guide -->\n", true, &mut tier_v);
    assert!(
        tier_v.len() == 3
            && tier_v[0].contains("Tier 1 scientist guide")
            && tier_v[0].contains("pzfx-format-specification.html")
            && tier_v[1].contains("<!-- Audience: Tier 2")
            && tier_v[2].contains("must declare page type")
    );

    let t2 = TestDir::new("docs-tier2-repo-paths");
    // CB-1142: every guide source must exist; seed the real (passing) guides, then drop one.
    let workspace = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    for g in super::super::sitemap::MANUAL_GUIDES {
        t2.write_bytes(g.repo_path, &std::fs::read(workspace.join(g.repo_path)).unwrap());
    }
    std::fs::remove_file(t2.join("docs/reference/fitting.md")).unwrap();
    assert!(super::check_guide_readability(t2.path()).unwrap_err().contains("docs/reference/fitting.md: guide source missing"));
    t2.write_bytes("docs/reference/fitting.md", &std::fs::read(workspace.join("docs/reference/fitting.md")).unwrap());
    t2.write(
        "docs/reference/analyses.md",
        "# Analyses\n\n<!-- Audience: Tier 2 Technical Reference (reference) -->\n\nSafe `subcrates/demo` and `web-apps/demo` prose describing statistical computation details cleanly for scientists.\n",
    );
    t2.write(
        "docs/privacy.html",
        "<!doctype html>\n<!-- Audience: Tier 2 Technical Reference (explanation) -->\n<html lang=\"en\"><body><main><p>Safe desktop-apps/demo text describing privacy handling clearly.</p></main></body></html>\n",
    );
    assert!(super::check_guide_readability(t2.path()).is_ok());

    t2.write(
        "docs/reference/analyses.md",
        "# Analyses\n\n<!-- Audience: Tier 2 Technical Reference (reference) -->\n\nOracles live in `crates/stats/tests/reference/r23_stats_oracles.json`.\n",
    );
    let err_md = super::check_guide_readability(t2.path()).unwrap_err();
    assert!(err_md.contains("Tier 2 user reference contains repo-internal path `crates/`"), "{err_md}");

    t2.write(
        "docs/reference/analyses.md",
        "# Analyses\n\n<!-- Audience: Tier 2 Technical Reference (reference) -->\n\nClean technical reference paragraph explaining curve fitting calculations clearly.\n",
    );
    t2.write(
        "docs/privacy.html",
        "<!doctype html>\n<!-- Audience: Tier 2 Technical Reference (explanation) -->\n<html lang=\"en\"><body><main><p>See apps/curvebook/src/main.</p></main></body></html>\n",
    );
    let err_html = super::check_guide_readability(t2.path()).unwrap_err();
    assert!(err_html.contains("Tier 2 user reference contains repo-internal path `apps/`"), "{err_html}");

    // Tier 1 Markdown guides and Tier 1 HTML landing pages must also reject repo-internal paths.
    t2.write(
        "docs/privacy.html",
        "<!doctype html>\n<!-- Audience: Tier 2 Technical Reference (explanation) -->\n<html lang=\"en\"><body><main><p>Clean privacy note.</p></main></body></html>\n",
    );
    t2.write(
        "docs/reference/get-started.md",
        "# Get Started\n\n<!-- Audience: Tier 1 Scientist Guide (tutorial) -->\n\nSee `crates/engine/src` for details.\n",
    );
    let err_t1_md = super::check_guide_readability(t2.path()).unwrap_err();
    assert!(err_t1_md.contains("Tier 1 scientist guide contains repo-internal path `crates/`"), "{err_t1_md}");

    t2.write(
        "docs/reference/get-started.md",
        "# Get Started\n\n<!-- Audience: Tier 1 Scientist Guide (tutorial) -->\n\nOpen CurveBook and create a table.\n",
    );
    t2.write(
        "docs/index.html",
        "<!doctype html>\n<!-- Audience: Tier 1 Scientist Guide (explanation) -->\n<html lang=\"en\"><body><main><p>Source lives under xtask/src/docs_site.</p></main></body></html>\n",
    );
    let err_t1_html = super::check_guide_readability(t2.path()).unwrap_err();
    assert!(err_t1_html.contains("Tier 1 landing page contains repo-internal path `xtask/`"), "{err_t1_html}");
}

#[test]
fn cb_1994_and_cb_1995_details_summary_raw_html_and_tex_symbol_enforcement() {
    use super::super::markdown::{IdentityResolver, render_markdown};

    // CB-1994: Attribute-free <details> and <summary> render as real tags with escaped summary text.
    let ok_md = "# Guide\n\n<details>\n<summary>Automation (CLI & JSON options)</summary>\n\n- Run `analysis.run`.\n\n</details>\n";
    let ok = render_markdown(ok_md, &IdentityResolver);
    assert!(ok.errors.is_empty(), "attribute-free details/summary must succeed: {:?}", ok.errors);
    assert!(
        ok.html.contains("<details>\n<summary>Automation (CLI &amp; JSON options)</summary>\n") && ok.html.contains("</details>\n"),
        "unexpected rendered details HTML:\n{}",
        ok.html
    );
    assert!(!ok.html.contains("&lt;details&gt;") && !ok.html.contains("&lt;summary&gt;"));

    // CB-1994: Attributes on details/summary, nested HTML inside summary, or any other HTML tag must error.
    for bad in [
        "<details open>\n<summary>Title</summary>\n</details>\n",
        "<details>\n<summary class=\"x\">Title</summary>\n</details>\n",
        "<details>\n<summary><b>Bold</b></summary>\n</details>\n",
        "<div>raw</div>\n",
        "Inline <span>tag</span>.\n",
    ] {
        let ren = render_markdown(bad, &IdentityResolver);
        assert!(ren.errors.iter().any(|e| e.contains("disallowed raw HTML")), "expected disallowed raw HTML error for `{bad}`, got {:?}", ren.errors);
    }

    // CB-1994: verify::check_unrendered_markup also rejects leaked escaped details/summary outside <code>/<pre>.
    assert!(check_unrendered_markup("page.html", "See &lt;details&gt; here").unwrap_err().contains("unrendered HTML tag"));
    assert!(check_unrendered_markup("page.html", "See &lt;/summary&gt; here").unwrap_err().contains("unrendered HTML tag"));
    // Released manuals are frozen output of an older tool, so the rule applies only to the current manual.
    assert!(check_unrendered_markup("latest/analyses/column.html", "&lt;details&gt;").is_err());
    assert!(check_unrendered_markup("v0.3/analyses/column.html", "&lt;details&gt;").is_ok());
    assert!(check_unrendered_markup("v0.3/analyses/column.html", "[!NOTE]").is_err());

    // CB-1995: \mid and \top render as Unicode symbols, while unknown TeX commands become errors.
    let math_ok =
        render_markdown("Conditional $P(Y=1 \\mid X)$ and transpose $\\mathbf{c}^\\top (Z^\\top Z)^{-1} \\mathbf{c}$.\n", &IdentityResolver);
    assert!(math_ok.errors.is_empty(), "known TeX symbols must succeed: {:?}", math_ok.errors);
    assert!(math_ok.html.contains("P(Y=1 ∣ X)"), "expected \\mid symbol in:\n{}", math_ok.html);
    assert!(math_ok.html.contains("<sup>⊤</sup>"), "expected \\top symbol in:\n{}", math_ok.html);

    let math_bad = render_markdown("Broken $x \\notarealcommand y$.\n", &IdentityResolver);
    assert!(
        math_bad.errors.iter().any(|e| e.contains("unknown TeX command `\\notarealcommand`")),
        "expected unknown TeX command error, got {:?}",
        math_bad.errors
    );
}

#[test]
fn doc_sync_coverage_rejects_undocumented_analysis_cli_mcp_scale_and_pref() {
    // 1. AnalysisKind zero silent fallback: only `imported-snapshot` may link to `registry/tables.html`.
    let mut facts = BTreeMap::new();
    let mut tables_facts = PageFacts::default();
    tables_facts.ids.insert(String::from("analysis-kind-survival"));
    tables_facts.ids.insert(String::from("analysis-kind-imported-snapshot"));
    facts.insert(String::from("registry/tables.html"), tables_facts);
    let mut surv_facts = PageFacts::default();
    surv_facts.ids.insert(String::from("analysis-survival"));
    facts.insert(String::from("analyses/survival.html"), surv_facts);

    let slugs = vec![String::from("survival"), String::from("imported-snapshot")];
    let ok_az = BTreeSet::from(["analyses/survival.html#analysis-survival", "registry/tables.html#analysis-kind-imported-snapshot"]);
    assert!(check_analysis_coverage(&slugs, &ok_az, &facts).is_ok());

    let fallback_az = BTreeSet::from(["registry/tables.html#analysis-kind-survival", "registry/tables.html#analysis-kind-imported-snapshot"]);
    let err = check_analysis_coverage(&slugs, &fallback_az, &facts).unwrap_err();
    assert!(err.contains("{#analysis-survival}") && err.contains("silent fallback"), "{err}");

    // 2. CLI subcommand prose sync (ignores `direct-command`, fails when a subcommand is missing).
    let cli_ids = ["info", "audit", "direct-command", "mcp"];
    assert!(check_cli_prose_sync("Run `info <file>`, `audit`, and `mcp --workdir .`.", &cli_ids).is_ok());
    let cli_err = check_cli_prose_sync("Run `info <file>` and `mcp`.", &cli_ids).unwrap_err();
    assert!(cli_err.contains("missing CLI subcommand `audit`"), "{cli_err}");

    // 3. Core MCP tool prose sync.
    let tools = ["inspect_project", "audit_project"];
    assert!(check_mcp_prose_sync("Use `inspect_project` and `audit_project`.", &tools).is_ok());
    let mcp_err = check_mcp_prose_sync("Use `inspect_project` only.", &tools).unwrap_err();
    assert!(mcp_err.contains("missing core MCP tool `audit_project`"), "{mcp_err}");

    // 4. AxisScale prose sync (word-bounded so `Ln` does not match `line`).
    let scales = ["Linear", "Log10", "Ln", "Symlog10", "Asinh"];
    assert!(check_axis_scale_prose_sync("| **Linear** | **Log10** | **Ln** | **Symlog10** | **Asinh** |", &scales).is_ok());
    let scale_err = check_axis_scale_prose_sync("Linear Log10 line Symlog10 Asinh", &scales).unwrap_err();
    assert!(scale_err.contains("missing AxisScale variant label `Ln`"), "{scale_err}");

    // 5. Preference key prose sync.
    let prefs = ["version", "locale", "export_figure_default"];
    assert!(check_preference_keys_prose_sync("Keys: `version`, `locale`, `export_figure_default`.", &prefs).is_ok());
    let pref_err = check_preference_keys_prose_sync("Keys: `version`, `locale`.", &prefs).unwrap_err();
    assert!(pref_err.contains("missing preference schema key `export_figure_default`"), "{pref_err}");
}
