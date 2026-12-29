//! Loader suite: the HTML contract in `site/search-worker/README.md`, the exclusions that keep
//! navigation, hidden UI and competitor names out of the index, and hostile-input robustness.
#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs;
use std::path::PathBuf;

use curvebook_search_loader::entities::decode;
use curvebook_search_loader::extract::{SectionKind, extract_az, extract_page, page_url, resolve};
use curvebook_search_loader::html::tokenize;
use curvebook_search_loader::shell::{MAIN_SLOT, TITLE_SLOT, build_shell};
use curvebook_search_loader::{LoaderError, build, is_indexed_page, run};
use proptest::prelude::*;

fn page(main: &str) -> String {
    format!(
        "<!doctype html><html><head><title>T — CurveBook</title></head><body><header><nav><a href=\"/\">Home</a></nav></header>\
         <main id=\"main\">{main}</main><footer>Footer text</footer></body></html>"
    )
}

#[test]
fn entities_decode_named_numeric_and_keep_unknown() {
    assert_eq!(decode("a &amp; b &lt;c&gt; &quot;d&quot; &#39;e&#39;"), "a & b <c> \"d\" 'e'");
    assert_eq!(decode("&#x160;&#237;d&#225;k &ndash; &nbsp;x"), "Šídák –  x");
    assert_eq!(decode("&bogus; & alone &#0; &#xD800; &;"), "&bogus; & alone &#0; &#xD800; &;");
    assert_eq!(decode("tail &amp"), "tail &amp");
}

#[test]
fn sections_split_at_h2_h3_with_id_and_keep_intro() {
    let html = page(
        "<h1 id=\"t\">Fit a curve</h1><p>Intro &amp; overview.</p>\
         <h2 id=\"goal\">Goal</h2><p>Find the EC<sub>50</sub>.</p><p>Second</p><p>para.</p>\
         <h2>No id</h2><p>Still goal.</p>\
         <h3 id=\"deep\">Deeper</h3><ul><li>one</li><li>two</li></ul>",
    );
    let s = extract_page("manual/latest/fitting.html", &html).unwrap();
    assert_eq!(s.len(), 3);
    assert_eq!(s[0].url, "https://curvebook.org/manual/latest/fitting.html");
    assert_eq!((s[0].heading.as_str(), s[0].body.as_str()), ("", "Intro & overview."));
    assert_eq!(s[1].url, "https://curvebook.org/manual/latest/fitting.html#goal");
    assert_eq!(s[1].heading, "Goal");
    assert_eq!(s[1].body, "Find the EC50. Second para. No id Still goal.");
    assert_eq!((s[2].heading.as_str(), s[2].body.as_str()), ("Deeper", "one two"));
    assert!(s.iter().all(|x| x.title == "Fit a curve" && x.kind == SectionKind::Page));
}

#[test]
fn navigation_hidden_ui_and_decoration_are_not_indexed() {
    let html = page(
        "<nav class=\"breadcrumbs\"><a href=\"../index.html\">Manual</a></nav><h1>Page</h1>\
         <details class=\"toc\"><summary>On this page</summary><ul><li><a href=\"#a\">TOCWORD</a></li></ul></details>\
         <p>Kept <span aria-hidden=\"true\">ARROW</span>text.</p>\
         <div id=\"cite-popover\" popover role=\"dialog\"><h2 id=\"cite-popover-title\">Cite</h2><p>POPWORD</p></div>\
         <button type=\"button\">BUTTONWORD</button><script>var SCRIPTWORD = '</p>';</script><style>p{}</style>\
         <div hidden><p>HIDDENWORD</p><div><p>nested</p></div></div><p>After.</p>\
         <details><summary>Open me</summary><p>Details body kept.</p></details>",
    );
    let s = extract_page("manual/latest/x.html", &html).unwrap();
    let all: String = s.iter().map(|x| format!("{} {} ", x.heading, x.body)).collect();
    for word in ["Manual", "TOCWORD", "ARROW", "Cite", "POPWORD", "BUTTONWORD", "SCRIPTWORD", "HIDDENWORD", "nested", "Footer", "Home"] {
        assert!(!all.contains(word), "{word} leaked into {all:?}");
    }
    assert!(s.iter().all(|x| !x.url.contains("cite-popover")));
    for word in ["Kept text.", "After.", "Open me", "Details body kept."] {
        assert!(all.contains(word), "{word} missing from {all:?}");
    }
}

#[test]
fn switching_section_is_excluded_and_its_marker_is_required() {
    let ok = page(
        "<h1>Home</h1><p>Welcome.</p><section id=\"switching\" aria-labelledby=\"switching-title\">\
         <h2 id=\"switching-title\">Coming from Acmestat?</h2><p>ACMEWORD pricing.</p><section><p>inner</p></section></section>\
         <h2 id=\"features\">Features</h2><p>Fit curves.</p>",
    );
    let s = extract_page("index.html", &ok).unwrap();
    assert_eq!(s.iter().map(|x| x.url.as_str()).collect::<Vec<_>>(), ["https://curvebook.org/", "https://curvebook.org/#features"]);
    assert!(s.iter().all(|x| !x.body.contains("ACMEWORD") && !x.heading.contains("Acmestat") && !x.body.contains("inner")));
    // If the section loses its marker, the loader refuses rather than leak the names.
    let renamed = page("<h1>Home</h1><section id=\"switching\"><h2 id=\"switching-title\">Coming from Acmestat?</h2></section>");
    assert!(matches!(extract_page("index.html", &renamed), Err(LoaderError::Contract { .. })));
}

#[test]
fn page_contract_errors() {
    let no_main = "<html><body><h1>x</h1></body></html>";
    assert!(matches!(extract_page("a.html", no_main), Err(LoaderError::Contract { detail, .. }) if detail.contains("<main>")));
    let two_mains = "<html><main><h1>x</h1><p>a</p></main><main><p>b</p></main></html>";
    assert!(matches!(extract_page("a.html", two_mains), Err(LoaderError::Contract { detail, .. }) if detail.contains("more than one")));
    let unclosed = "<html><main><h1>x</h1>";
    assert!(matches!(extract_page("a.html", unclosed), Err(LoaderError::Contract { .. })));
    let no_h1 = page("<p>body only</p>");
    assert!(matches!(extract_page("a.html", &no_h1), Err(LoaderError::Contract { detail, .. }) if detail.contains("h1")));
    let no_body = page("<h1>Heading only</h1>");
    assert!(matches!(extract_page("a.html", &no_body), Err(LoaderError::Contract { detail, .. }) if detail.contains("content")));
    assert!(matches!(extract_page("a.html", "<main><!-- open"), Err(LoaderError::Html { .. })));
    assert!(matches!(extract_page("a.html", "<main><a href=\"x>"), Err(LoaderError::Html { .. })));
}

#[test]
fn html_raw_text_and_abrupt_comments_follow_html5() {
    // `</titlebar>` inside `<title>` must not prematurely terminate `<title>`.
    let html = "<!doctype html><html><head><title>A </titlebar> B</title></head><body><!--><main><h1>Ok</h1><p>Body.</p></main></body></html>";
    let s = extract_page("manual/latest/raw.html", html).unwrap();
    assert_eq!(s.len(), 1);
    assert_eq!((s[0].title.as_str(), s[0].body.as_str()), ("Ok", "Body."));
    let tokens = tokenize(html).unwrap();
    assert!(tokens.iter().any(|t| matches!(t.kind, curvebook_search_loader::html::Kind::Text) && t.source(html) == "A </titlebar> B"));
}

#[test]
fn az_entries_need_a_badge_and_resolve_relative_links() {
    let html = page(
        "<nav class=\"breadcrumbs\"><ol><li><a href=\"index.html\">Manual</a> <span class=\"badge\">Noise</span></li></ol></nav>\
         <h1>A–Z</h1><a href=\"stray.html\">Stray</a><ul class=\"az-letters\"><li><a href=\"#letter-A\">A</a></li><li><span>Y</span></li></ul>\
         <h2 id=\"letter-A\">A</h2><ul>\
         <li><a href=\"registry/equations.html#eq-agonist\">[Agonist] vs. response<span aria-hidden=\"true\">→</span></a> <span class=\"badge\">Fit <span>Equation</span> (Dose-Response — Stimulation)</span></li>\
         <li><a href=\"analyses.html#welch\">Welch&#39;s t test</a> <span class=\"badge\">Analysis</span></li>\
         <li><a href=\"../../faq.html\">FAQ</a> <span class=\"badge\">Page</span></li></ul>",
    );
    let e = extract_az("manual/latest/az-index.html", &html).unwrap();
    assert_eq!(e.len(), 3);
    assert_eq!(e[0].url, "https://curvebook.org/manual/latest/registry/equations.html#eq-agonist");
    assert_eq!((e[0].heading.as_str(), e[0].category.as_str()), ("[Agonist] vs. response", "Fit Equation (Dose-Response — Stimulation)"));
    assert!(e.iter().all(|x| x.title.is_empty() && x.body.is_empty()));
    assert_eq!((e[1].heading.as_str(), e[1].kind), ("Welch's t test", SectionKind::Az));
    assert_eq!(e[2].url, "https://curvebook.org/faq.html");
    assert!(matches!(
        extract_az("manual/latest/az-index.html", &page("<h1>A–Z</h1><ul><li><a href=\"#letter-A\">A</a></li></ul>")),
        Err(LoaderError::Contract { .. })
    ));
}

#[test]
fn urls_resolve_against_the_staged_path() {
    assert_eq!(page_url("index.html"), "https://curvebook.org/");
    assert_eq!(resolve("manual/latest/workflows/a.html", "../fitting.html#x").as_deref(), Some("https://curvebook.org/manual/latest/fitting.html#x"));
    assert_eq!(resolve("manual/latest/a.html", "./b.html").as_deref(), Some("https://curvebook.org/manual/latest/b.html"));
    assert_eq!(resolve("manual/latest/a.html", "#top").as_deref(), Some("https://curvebook.org/manual/latest/a.html#top"));
    assert_eq!(resolve("manual/latest/a.html", "/faq.html").as_deref(), Some("https://curvebook.org/faq.html"));
    assert_eq!(resolve("manual/latest/az-index.html", "../../index.html").as_deref(), Some("https://curvebook.org/"));
    assert_eq!(resolve("manual/latest/az-index.html", "../../index.html#features").as_deref(), Some("https://curvebook.org/#features"));
    assert_eq!(resolve("index.html", "/index.html").as_deref(), Some("https://curvebook.org/"));
    assert_eq!(resolve("index.html", "/index.html#features").as_deref(), Some("https://curvebook.org/#features"));
    assert_eq!(resolve("manual/latest/az-index.html", "index.html").as_deref(), Some("https://curvebook.org/manual/latest/index.html"));
    assert_eq!(
        resolve("manual/latest/az-index.html", "registry/commands.html#cmd:create").as_deref(),
        Some("https://curvebook.org/manual/latest/registry/commands.html#cmd:create")
    );
    assert_eq!(resolve("a.html", "../../escape.html"), None);
    assert_eq!(resolve("a.html", "mailto:x@example.org"), None);
    assert_eq!(resolve("a.html", "javascript:alert(1)"), None);
    assert_eq!(resolve("a.html", "//evil.example/x"), None);
}

#[test]
fn indexed_page_rules() {
    for yes in [
        "faq.html",
        "index.html",
        "manual/latest/fitting.html",
        "manual/latest/workflows/dose-response-curve-ec50.html",
        "manual/latest/registry/cli.html",
        "manual/latest/registry/commands.html",
        "manual/latest/registry/equations.html",
        "manual/latest/registry/defaults.html",
    ] {
        assert!(is_indexed_page(yes), "{yes}");
    }
    for no in [
        "404.html",
        "compare.html",
        "manual/latest/index.html",
        "manual/latest/az-index.html",
        "manual/latest/section-fitting.html",
        "manual/latest/reference.html",
        "manual/latest/support.html",
        "manual/latest/registry/index.html",
        "manual/latest/registry/section-hub.html",
        "manual/v0.1/fitting.html",
        "manual/index.html",
        "site.css",
    ] {
        assert!(!is_indexed_page(no), "{no}");
    }
}

#[test]
fn registry_pages_skip_pre_dumps_and_index_cards_and_rows() {
    let cli_html = page(
        "<h1>CLI subcommands and flags registry</h1>\
         <p class=\"lead\">Typed command and flag catalog.</p>\
         <h2 id=\"cli-subcommands\">Subcommands</h2>\
         <div class=\"entry-card\" id=\"cli-convert\" tabindex=\"-1\">\
           <h3><code>convert</code></h3>\
           <p>Convert archives or export figures.</p>\
           <pre><code class=\"language-sh\">SCHEMA_DUMP_SECRET curvebook-cli convert</code></pre>\
           <div class=\"table-wrap\"><table>\
             <thead><tr><th>Flag</th><th>Default</th><th>Description</th></tr></thead>\
             <tbody>\
               <tr><td><code>--xlsx-fill-merged</code></td><td>false</td><td>Expand merged cells before slicing.</td></tr>\
             </tbody>\
           </table></div>\
         </div>",
    );
    let cli = extract_page("manual/latest/registry/cli.html", &cli_html).unwrap();
    let card = cli.iter().find(|s| s.url == "https://curvebook.org/manual/latest/registry/cli.html#cli-convert").unwrap();
    assert_eq!(card.title, "CLI subcommands and flags registry");
    assert_eq!(card.heading, "convert");
    assert!(card.body.contains("Convert archives or export figures."));
    assert!(card.body.contains("--xlsx-fill-merged"));
    assert!(card.body.contains("Expand merged cells before slicing."));
    assert!(!card.body.contains("SCHEMA_DUMP_SECRET"));
    assert!(!card.body.contains("Flag Default Description"));

    let cmd_html = page(
        "<h1>Engine and UI command registry</h1>\
         <h2 id=\"engine-commands\">Engine Commands</h2>\
         <div class=\"entry-card\" id=\"cmd-project-audit\" tabindex=\"-1\">\
           <h4><code>project.audit</code> — Audit Project</h4>\
           <p>Run read-only pre-flight audit checks.</p>\
           <div class=\"badge-row\">\
             <span class=\"badge\">group: project</span>\
             <span class=\"badge\">effects: IDEMPOTENT</span>\
           </div>\
           <pre><code class=\"language-json\">{\"$schema\":\"RAW_JSON_SCHEMA_DUMP\"}</code></pre>\
         </div>",
    );
    let cmds = extract_page("manual/latest/registry/commands.html", &cmd_html).unwrap();
    let audit = cmds.iter().find(|s| s.url == "https://curvebook.org/manual/latest/registry/commands.html#cmd-project-audit").unwrap();
    assert_eq!(audit.heading, "project.audit — Audit Project");
    assert!(audit.body.contains("Run read-only pre-flight audit checks."));
    assert!(audit.body.contains("group: project"));
    assert!(audit.body.contains("effects: IDEMPOTENT"));
    assert!(!audit.body.contains("RAW_JSON_SCHEMA_DUMP"));
    assert!(!audit.body.contains("$schema"));

    let table_html = page(
        "<h1>Shortcuts, palettes and formats</h1>\
         <h2 id=\"desktop-ui-shortcuts\">Desktop Shortcuts</h2>\
         <div class=\"table-wrap\"><table>\
           <thead><tr><th>Action</th><th>Windows</th><th>Command ID</th></tr></thead>\
           <tbody>\
             <tr id=\"shortcut-ui-navigator-toggle\" tabindex=\"-1\"><td>Project Navigator</td><td><code>Ctrl+B</code></td><td><code>ui.navigator.toggle</code></td></tr>\
           </tbody>\
         </table></div>\
         <h2 id=\"palettes\">Palettes</h2>\
         <div class=\"table-wrap\"><table>\
           <thead><tr><th>Palette</th><th>Swatches</th></tr></thead>\
           <tbody>\
             <tr id=\"palette-curvebook-bright\" tabindex=\"-1\"><td>Curvebook bright</td><td><code>#383CBA #F1300B</code></td></tr>\
           </tbody>\
         </table></div>\
         <h2 id=\"formats\">Formats</h2>\
         <div class=\"table-wrap\"><table>\
           <thead><tr><th>Format ID</th><th>Label</th><th>Extensions</th><th>Category</th></tr></thead>\
           <tbody>\
             <tr id=\"format-csv\" tabindex=\"-1\"><td><code>csv</code></td><td>Comma-Separated Values</td><td><code>.csv</code></td><td>Delimited Text</td></tr>\
           </tbody>\
         </table></div>\
         <pre><code class=\"language-json\">{\"outer\":\"OUTER_PRE_DUMP\"}</code></pre>",
    );
    let rows = extract_page("manual/latest/registry/shortcuts.html", &table_html).unwrap();
    let shortcut = rows.iter().find(|s| s.url == "https://curvebook.org/manual/latest/registry/shortcuts.html#shortcut-ui-navigator-toggle").unwrap();
    assert_eq!(shortcut.heading, "Project Navigator");
    assert_eq!(shortcut.body, "Ctrl+B ui.navigator.toggle");
    let palette = rows.iter().find(|s| s.url == "https://curvebook.org/manual/latest/registry/shortcuts.html#palette-curvebook-bright").unwrap();
    assert_eq!(palette.heading, "Curvebook bright");
    assert_eq!(palette.body, "#383CBA #F1300B");
    let format = rows.iter().find(|s| s.url == "https://curvebook.org/manual/latest/registry/shortcuts.html#format-csv").unwrap();
    assert_eq!(format.heading, "Comma-Separated Values");
    assert_eq!(format.body, ".csv Delimited Text");
    assert!(rows.iter().all(|s| !s.body.contains("OUTER_PRE_DUMP")));
}

#[test]
fn normal_pages_keep_pre_blocks() {
    let html = page(
        "<h1>CLI reference</h1>\
         <h2 id=\"examples\">Examples</h2>\
         <p>Convert a workbook.</p>\
         <pre><code class=\"language-sh\">curvebook-cli convert in.xlsx out.curvebook --xlsx-fill-merged</code></pre>",
    );
    let s = extract_page("manual/latest/automation/cli.html", &html).unwrap();
    assert_eq!(s.len(), 1);
    assert_eq!(s[0].url, "https://curvebook.org/manual/latest/automation/cli.html#examples");
    assert!(s[0].body.contains("curvebook-cli convert in.xlsx out.curvebook --xlsx-fill-merged"));
}

const NOT_FOUND: &str = "<!doctype html><html><head><meta charset=\"utf-8\">\
<meta name=\"description\" content=\"Page not found\">\
<meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; style-src 'self'\">\
<title>Page not found (404) — CurveBook</title><link rel=\"stylesheet\" href=\"/site.css\"><link rel=\"icon\" href=\"images/i.png\"></head>\
<body><a class=\"skip-link\" href=\"#main\">Skip</a><header><a href=\"/\">Home</a><a href=\"https://github.com/x\">GitHub</a>\
<form class=\"site-search\" role=\"search\" action=\"https://search.curvebook.org/search\" method=\"get\"><input name=\"q\"></form></header>\
<main id=\"main\" tabindex=\"-1\"><h1>Page not found.</h1><main>odd nesting</main><p>gone</p></main>\
<footer><a href=\"/privacy.html\">Privacy</a> <a href=\"mailto:a@b.c\">Mail</a></footer></body></html>";

#[test]
fn shell_rewrites_links_and_replaces_title_main_csp_and_header_form() {
    let shell = build_shell(NOT_FOUND).unwrap();
    assert!(shell.contains(&format!("<title>{TITLE_SLOT}</title>")));
    assert!(shell.contains(&format!("<main id=\"main\" tabindex=\"-1\">{MAIN_SLOT}</main>")));
    assert!(shell.contains("href=\"https://curvebook.org/site.css\""));
    assert!(shell.contains("href=\"https://curvebook.org/images/i.png\""));
    assert!(shell.contains("<a href=\"https://curvebook.org/\">Home</a>"));
    assert!(shell.contains("href=\"https://curvebook.org/privacy.html\""));
    assert!(shell.contains("href=\"https://github.com/x\"") && shell.contains("href=\"mailto:a@b.c\"") && shell.contains("href=\"#main\""));
    for gone in ["Content-Security-Policy", "Page not found", "gone", "odd nesting", "<form", "name=\"description\"", "href=\"/"] {
        assert!(!shell.contains(gone), "{gone} survived in {shell}");
    }
    assert_eq!(shell.matches(MAIN_SLOT).count(), 1);
}

#[test]
fn shell_missing_markers_are_errors() {
    for (marker, broken) in [
        ("csp", NOT_FOUND.replace("http-equiv=\"Content-Security-Policy\"", "name=\"x\"")),
        ("title", NOT_FOUND.replace("<title>Page not found (404) — CurveBook</title>", "")),
        ("dup-title", NOT_FOUND.replace("</head>", "<title>Two</title></head>")),
        ("main", NOT_FOUND.replace("<main id=\"main\" tabindex=\"-1\">", "<div>").replace("<main>odd nesting</main>", "")),
        ("dup-main", NOT_FOUND.replace("<footer>", "<main>Two</main><footer>")),
        ("unexpected-form", NOT_FOUND.replace("class=\"site-search\"", "class=\"other\"")),
        ("slot", NOT_FOUND.replace("gone", "{{gone}}")),
        ("unclosed", NOT_FOUND.replace("</main>\n<footer>", "").replace("</main><footer>", "<footer>").replace("<main>odd nesting</main>", "")),
    ] {
        assert!(matches!(build_shell(&broken), Err(LoaderError::Contract { .. })), "{marker}: {:?}", build_shell(&broken));
    }
}

fn scratch(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn write(root: &std::path::Path, rel: &str, body: &str) {
    let path = root.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, body).unwrap();
}

#[test]
fn run_reads_a_staged_site_and_writes_sections_and_shell() {
    let site = scratch("site");
    write(&site, "index.html", &page("<h1>Home</h1><p>Welcome home.</p>"));
    write(&site, "404.html", NOT_FOUND);
    write(&site, "site.css", "body{}");
    write(&site, "manual/latest/fitting.html", &page("<h1>Fitting</h1><h2 id=\"rout\">ROUT outliers</h2><p>Robust fit.</p>"));
    write(&site, "manual/latest/section-fitting.html", &page("<h1>Hub</h1><p>HUBWORD</p>"));
    write(
        &site,
        "manual/latest/registry/equations.html",
        &page(
            "<h1>Eq</h1><table><tbody><tr id=\"eq-demo\"><td><code>demo_4pl</code></td><td>Four-parameter model</td></tr></tbody></table>\
             <pre>REG_PRE_DUMP</pre>",
        ),
    );
    write(
        &site,
        "manual/latest/az-index.html",
        &page("<h1>A–Z</h1><ul><li><a href=\"fitting.html#rout\">ROUT</a> <span class=\"badge\">Analysis</span></li></ul>"),
    );
    write(&site, "manual/v0.1/fitting.html", &page("<h1>Old</h1><p>OLDWORD</p>"));
    let out = site.join("out");
    let o = run(&site, &out).unwrap();
    assert_eq!((o.pages, o.az_entries), (3, 1));
    let json = fs::read_to_string(out.join("sections.json")).unwrap();
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    let rows = v.as_array().unwrap();
    assert_eq!(rows.len(), 4);
    assert!(rows.iter().enumerate().all(|(i, r)| r["id"] == i));
    assert_eq!(rows[3]["kind"], "az");
    assert_eq!(rows[1]["url"], "https://curvebook.org/manual/latest/fitting.html#rout");
    assert_eq!(rows[2]["url"], "https://curvebook.org/manual/latest/registry/equations.html#eq-demo");
    assert_eq!(rows[2]["heading"], "demo_4pl");
    assert_eq!(rows[2]["body"], "Four-parameter model");
    for word in ["HUBWORD", "REG_PRE_DUMP", "OLDWORD"] {
        assert!(!json.contains(word), "{word}");
    }
    assert!(fs::read_to_string(out.join("shell.html")).unwrap().contains(MAIN_SLOT));
    assert!(!out.join(".sections.json.tmp").exists());

    fs::remove_file(site.join("manual/latest/az-index.html")).unwrap();
    assert!(matches!(build(&site), Err(LoaderError::Io { .. })));
    assert!(matches!(build(&scratch("empty")), Err(LoaderError::Contract { .. })));
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 512, ..ProptestConfig::default() })]

    #[test]
    fn hostile_html_never_panics(
        s in "(<|>|/|!|-|=|\"|'|&|#|;|main|h1|h2 id=x|h3|h4|div class=\"entry-card\" id=c|tr id=r|td|th|thead|pre|script|title|form|popover|[a-zé ]){0,80}"
    ) {
        let _ = tokenize(&s);
        let _ = extract_page("x.html", &s);
        let _ = extract_page("manual/latest/registry/x.html", &s);
        let _ = extract_az("manual/latest/az-index.html", &s);
        let _ = build_shell(&s);
        let _ = decode(&s);
    }

    #[test]
    fn arbitrary_text_never_panics(s in any::<String>()) {
        let _ = tokenize(&s);
        let _ = extract_page("x.html", &s);
        let _ = extract_page("manual/latest/registry/x.html", &s);
        let _ = build_shell(&s);
        let _ = decode(&s);
    }

    #[test]
    fn token_spans_cover_the_document_in_order(s in "(<p>|</p>|<a href=\"x\">|</a>|<!-- c -->|text|é|&amp;| ){0,40}") {
        if let Ok(tokens) = tokenize(&s) {
            let mut at = 0;
            for t in &tokens {
                prop_assert_eq!(t.start, at);
                prop_assert!(t.end > t.start);
                at = t.end;
            }
            prop_assert_eq!(at, s.len());
        }
    }
}
