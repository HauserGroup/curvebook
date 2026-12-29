//! Flat two-surface static HTML5 page template shared by every generated manual page
//! and the manual versions index / 404 pages.

use std::fmt::Write as _;

use super::markdown::{TocHeading, escape_html as eh, extract_leading_h1, push_html_escaped};
use super::sitemap::NavGroup;

pub const STRICT_CSP: &str =
    "default-src 'none'; style-src 'self'; img-src 'self'; base-uri 'none'; form-action https://search.curvebook.org; connect-src 'none'";
pub const STRICT_CSP_NO_FORMS: &str = "default-src 'none'; style-src 'self'; img-src 'self'; base-uri 'none'; form-action 'none'; connect-src 'none'";
pub const SOCIAL_IMAGE_ALT: &str = "CurveBook dark-theme Page Layout Composer showing a two-panel publication figure with a 4PL dose-response curve, potency bar chart with significance brackets, embedded summary table, and millimeter rulers.";
pub const SOCIAL_IMAGE_WIDTH: &str = "1440";
pub const SOCIAL_IMAGE_HEIGHT: &str = "900";
pub const FOOTER_AFFILIATION: &str = "Developed in the <a href=\"https://hausergroup.org\">Hauser Group</a>.";
pub const FOOTER_TEXT: &str = "<strong>Licence:</strong> <a href=\"https://github.com/HauserGroup/curvebook/blob/main/LICENSE-MIT\">MIT</a> OR <a href=\"https://github.com/HauserGroup/curvebook/blob/main/LICENSE-APACHE\">Apache-2.0</a>. CurveBook is an independently implemented clean-room project built from published scientific references and empirical file-format observations, without inspecting proprietary binaries or copying proprietary code or assets. It runs locally and sends no telemetry. This site is hosted on GitHub Pages, which logs visitor IP addresses for security.";

pub const SHARED_ORG_META_BLOCK: &str = "<!-- shared-org-meta:start -->\n\
    <meta itemprop=\"sameAs\" content=\"https://github.com/HauserGroup/curvebook\">\n\
    <meta itemprop=\"sameAs\" content=\"https://doi.org/10.5281/zenodo.24687273\">\n\
    <meta itemprop=\"sameAs\" content=\"https://apps.microsoft.com/detail/9PJ2H7W5LDWJ\">\n\
    <meta itemprop=\"sameAs\" content=\"https://alternativeto.net/software/curvebook/\">\n\
    <meta itemprop=\"sameAs\" content=\"https://sourceforge.net/software/product/CurveBook/\">\n\
    <meta itemprop=\"sameAs\" content=\"https://glama.ai/mcp/servers/HauserGroup/curvebook\">\n\
    <meta itemprop=\"sameAs\" content=\"https://bio.tools/curvebook\">\n\
    <meta itemprop=\"sameAs\" content=\"https://grok-build.directory/plugins/curvebook\">\n\
    <meta itemprop=\"sameAs\" content=\"https://www.wikidata.org/wiki/Q142424578\">\n\
    <meta itemprop=\"sameAs\" content=\"https://www.saashub.com/curvebook\">\n\
    <meta itemprop=\"sameAs\" content=\"https://scicrunch.org/scicrunch/resolver/SCR_029399\">\n\
    <span itemprop=\"author\" itemscope itemtype=\"https://schema.org/Person\">\n\
      <meta itemprop=\"name\" content=\"Jakob Madsen\">\n\
      <meta itemprop=\"sameAs\" content=\"https://orcid.org/0000-0002-2841-7284\">\n\
    </span>\n\
    <span itemprop=\"author\" itemscope itemtype=\"https://schema.org/ResearchOrganization\">\n\
      <meta itemprop=\"name\" content=\"Hauser Group\">\n\
      <meta itemprop=\"url\" content=\"https://hausergroup.org/\">\n\
    </span>\n\
    <!-- shared-org-meta:end -->";

#[must_use]
pub fn render_shared_footer_block() -> String {
    format!("<!-- shared-footer:start -->\n      <p>{FOOTER_AFFILIATION}</p>\n      <p>{FOOTER_TEXT}</p>\n      <!-- shared-footer:end -->")
}

#[must_use]
pub fn render_shared_org_meta_block() -> String {
    String::from(SHARED_ORG_META_BLOCK)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SiteMeta {
    pub version_label: String,
    pub commit_sha: Option<String>,
    pub release_date: Option<String>,
    pub is_release_snapshot: bool,
    pub is_tagged_release: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SidebarChild {
    pub title: String,
    pub rel_path: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SidebarSection {
    pub id: &'static str,
    pub title: String,
    pub href: String,
    pub children: Vec<SidebarChild>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SidebarGroup {
    pub group: NavGroup,
    pub sections: Vec<SidebarSection>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NavLink {
    pub label: String,
    pub rel_path: String,
}

pub struct PageSpec<'a> {
    pub title: &'a str,
    pub description: &'a str,
    pub rel_path: &'a str,
    pub section_title: &'a str,
    pub section_rel_path: Option<&'a str>,
    pub nav_group: Option<NavGroup>,
    pub active_section_id: Option<&'a str>,
    pub sidebar_groups: &'a [SidebarGroup],
    pub h1: &'a str,
    pub toc_headings: &'a [TocHeading],
    pub body_html: &'a str,
    pub body_has_h1: bool,
    pub prev: Option<&'a NavLink>,
    pub next: Option<&'a NavLink>,
    pub meta: &'a SiteMeta,
}

#[must_use]
pub fn rel_href(from_rel: &str, to_rel: &str) -> String {
    format!("{}{to_rel}", "../".repeat(from_rel.matches('/').count()))
}

#[must_use]
pub fn asset_prefix(from_rel: &str, is_release_snapshot: bool) -> String {
    "../".repeat(from_rel.matches('/').count() + usize::from(is_release_snapshot) * 2)
}

struct DocHead<'a> {
    description: &'a str,
    title: &'a str,
    title_suffix: &'a str,
    assets: &'a str,
    robots: Option<&'a str>,
    canonical_url: Option<&'a str>,
    emit_social_meta: bool,
    emit_agent_links: bool,
    shell_class: &'a str,
}

fn write_doc_open(out: &mut String, h: &DocHead<'_>) {
    let (desc, title, assets) = (eh(h.description), eh(h.title), eh(h.assets));
    let _ = write!(
        out,
        "<!doctype html>\n<html lang=\"en\">\n<head>\n  <meta charset=\"utf-8\">\n  <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n  <meta name=\"description\" content=\"{desc}\">\n"
    );
    if let Some(robots) = h.robots {
        let _ = writeln!(out, "  <meta name=\"robots\" content=\"{robots}\">");
    }
    let _ =
        writeln!(out, "  <meta name=\"referrer\" content=\"no-referrer\">\n  <meta http-equiv=\"Content-Security-Policy\" content=\"{STRICT_CSP}\">");
    let _ = writeln!(out, "  <meta name=\"color-scheme\" content=\"light\">\n  <title>{title}{}</title>", h.title_suffix);
    if let Some(url) = h.canonical_url {
        let u = eh(url);
        let _ = writeln!(out, "  <link rel=\"canonical\" href=\"{u}\">");
        if h.emit_agent_links {
            let _ = write!(
                out,
                "  <link rel=\"alternate\" type=\"text/markdown\" title=\"Agent setup guide\" href=\"{assets}agents.md\">\n  <link rel=\"alternate\" type=\"text/markdown\" title=\"LLMs documentation index\" href=\"{assets}llms.txt\">\n  <link rel=\"alternate\" type=\"application/json\" title=\"MCP server card\" href=\"{assets}.well-known/mcp/server-card.json\">\n  <link rel=\"alternate\" type=\"application/atom+xml\" title=\"CurveBook Releases\" href=\"{assets}releases.xml\">\n"
            );
        }
        if h.emit_social_meta {
            let _ = write!(
                out,
                "  <meta property=\"og:type\" content=\"article\">\n  <meta property=\"og:site_name\" content=\"CurveBook\">\n  <meta property=\"og:title\" content=\"{title}{}\">\n  <meta property=\"og:description\" content=\"{desc}\">\n  <meta property=\"og:url\" content=\"{u}\">\n  <meta property=\"og:image\" content=\"{}images/workspace-layout-dark.png\">\n  <meta property=\"og:image:alt\" content=\"{}\">\n  <meta property=\"og:image:width\" content=\"{SOCIAL_IMAGE_WIDTH}\">\n  <meta property=\"og:image:height\" content=\"{SOCIAL_IMAGE_HEIGHT}\">\n  <meta name=\"twitter:card\" content=\"summary_large_image\">\n",
                h.title_suffix,
                eh(super::seo::SITE_BASE_URL),
                eh(SOCIAL_IMAGE_ALT),
            );
        }
    }
    let _ = write!(
        out,
        "  <link rel=\"icon\" type=\"image/png\" href=\"{assets}images/curvebook.png\">\n  <link rel=\"stylesheet\" href=\"{assets}site.css\">\n</head>\n<body>\n  <a class=\"skip-link\" href=\"#main\">Skip to content</a>\n  <div class=\"{}\">\n",
        h.shell_class
    );
}

/// The one search form allowed on published pages (`R12.19`); `verify.rs` accepts exactly this shape.
pub const SEARCH_ACTION: &str = "https://search.curvebook.org/search";
pub const SEARCH_FORM_HTML: &str = "        <form class=\"site-search\" role=\"search\" action=\"https://search.curvebook.org/search\" method=\"get\">\n          <label class=\"visually-hidden\" for=\"site-search-q\">Search the CurveBook site</label>\n          <input type=\"search\" id=\"site-search-q\" name=\"q\" maxlength=\"200\" placeholder=\"Search docs…\">\n          <button type=\"submit\">Search</button>\n        </form>\n";

/// Renders the published site header (with the search form). Local preview builds use the separate
/// manual-only header in `render_header`, which omits the search form.
fn write_main_site_header(out: &mut String, assets: &str, home_href: &str, docs_href: &str, docs_current: bool) {
    let (a, h, d, cur) = (eh(assets), eh(home_href), eh(docs_href), if docs_current { " aria-current=\"page\"" } else { "" });
    let _ = write!(
        out,
        "    <header class=\"site-header\">\n      <div class=\"header-inner\">\n        <a class=\"wordmark\" href=\"{h}\">\n          <img src=\"{a}images/curvebook.png\" width=\"32\" height=\"32\" alt=\"\">\n          <span>CurveBook</span>\n        </a>\n        <nav class=\"site-nav\" aria-label=\"Main navigation\">\n          <a href=\"{h}\">Home</a>\n          <a href=\"{d}\"{cur}>Documentation</a>\n"
    );
    for (file, label) in
        [("compare.html", "Compare"), ("open-pzfx-files.html", ".pzfx &amp; .prism"), ("tutorials.html", "Tutorials"), ("releases.html", "Releases")]
    {
        let _ = writeln!(out, "          <a href=\"{a}{file}\">{label}</a>");
    }
    out.push_str("          <a class=\"nav-icon\" href=\"https://github.com/HauserGroup/curvebook\" aria-label=\"GitHub\" title=\"GitHub\"><svg viewBox=\"0 0 16 16\" width=\"18\" height=\"18\" fill=\"currentColor\" aria-hidden=\"true\"><path d=\"M8 0C3.58 0 0 3.58 0 8c0 3.54 2.29 6.53 5.47 7.59.4.07.55-.17.55-.38 0-.19-.01-.82-.01-1.49-2.01.37-2.53-.49-2.69-.94-.09-.23-.48-.94-.82-1.13-.28-.15-.68-.52-.01-.53.63-.01 1.08.58 1.23.82.72 1.21 1.87.87 2.33.66.07-.52.28-.87.51-1.07-1.78-.2-3.64-.89-3.64-3.95 0-.87.31-1.59.82-2.15-.08-.2-.36-1.02.08-2.12 0 0 .67-.21 2.2.82.64-.18 1.32-.27 2-.27s1.36.09 2 .27c1.53-1.04 2.2-.82 2.2-.82.44 1.1.16 1.92.08 2.12.51.56.82 1.27.82 2.15 0 3.07-1.87 3.75-3.65 3.95.29.25.54.73.54 1.48 0 1.07-.01 1.93-.01 2.2 0 .21.15.46.55.38A8.01 8.01 0 0 0 16 8c0-4.42-3.58-8-8-8z\"/></svg></a>\n        </nav>\n");
    out.push_str(SEARCH_FORM_HTML);
    out.push_str("      </div>\n    </header>\n");
}

fn write_doc_close(out: &mut String, footer_links_html: &str, commit_sha: Option<&str>) {
    let _ = write!(
        out,
        "    <footer class=\"site-footer\">\n      <p>{FOOTER_AFFILIATION}</p>\n      <p>{FOOTER_TEXT}</p>\n      <p class=\"footer-links\">\n{footer_links_html}        <a href=\"https://github.com/HauserGroup/curvebook\">Source code and credits <span aria-hidden=\"true\">↗</span></a>\n"
    );
    if let Some(sha) = commit_sha {
        let _ = writeln!(out, "        <span>Commit <code>{}</code></span>", eh(short_commit_sha(sha)));
    }
    out.push_str("      </p>\n    </footer>\n  </div>\n</body>\n</html>\n");
}

fn short_commit_sha(sha: &str) -> &str {
    sha.char_indices().nth(10).and_then(|(idx, _)| sha.get(..idx)).unwrap_or(sha)
}

#[must_use]
pub fn render_page(spec: &PageSpec<'_>) -> String {
    let (root, assets, canonical) =
        (rel_href(spec.rel_path, ""), asset_prefix(spec.rel_path, spec.meta.is_release_snapshot), super::seo::manual_canonical_url(spec.rel_path));
    let mut out = String::with_capacity(spec.body_html.len() + 4096);
    write_doc_open(
        &mut out,
        &DocHead {
            description: spec.description,
            title: spec.title,
            title_suffix: " — CurveBook Documentation",
            assets: &assets,
            robots: None,
            canonical_url: Some(&canonical),
            emit_social_meta: true,
            emit_agent_links: spec.meta.is_release_snapshot,
            shell_class: "site-shell is-manual",
        },
    );
    render_header(spec, &root, &assets, &mut out);
    render_version_banner(spec, &root, &mut out);
    let has_sidebar = !spec.sidebar_groups.is_empty();
    if has_sidebar {
        out.push_str("    <div class=\"manual-layout\">\n");
        render_sidebar(spec, &root, &mut out);
    }
    if spec.rel_path.starts_with("workflows/") && spec.rel_path.ends_with(".html") {
        let _ = writeln!(
            out,
            "    <main id=\"main\" tabindex=\"-1\">\n      <article class=\"overview doc-body\" itemscope itemtype=\"https://schema.org/TechArticle\">\n        <meta itemprop=\"headline\" content=\"{}\">\n        <meta itemprop=\"description\" content=\"{}\">\n        <meta itemprop=\"url\" content=\"{}\">\n        <span itemprop=\"author\" itemscope itemtype=\"https://schema.org/Organization\"><meta itemprop=\"name\" content=\"CurveBook\"></span>",
            eh(spec.title),
            eh(spec.description),
            eh(&canonical),
        );
    } else {
        out.push_str("    <main id=\"main\" tabindex=\"-1\">\n      <article class=\"overview doc-body\">\n");
    }
    render_breadcrumbs(spec, &root, &assets, &mut out);
    render_article_heading_toc_body(spec, &mut out);
    render_pager(spec, &mut out);
    out.push_str("      </article>\n    </main>\n");
    if has_sidebar {
        out.push_str("    </div>\n");
    }
    let footer_links = if spec.meta.is_release_snapshot {
        let (a, r) = (eh(&assets), eh(&root));
        format!(
            concat!(
                "        <a href=\"{a}\">Home</a>\n",
                "        <a href=\"{a}statistical-methods.html\">Methods</a>\n",
                "        <a href=\"{a}automation.html\">Automation</a>\n",
                "        <a href=\"{a}verification.html\">Verification</a>\n",
                "        <a href=\"{a}faq.html\">FAQ</a>\n",
                "        <a href=\"{a}privacy.html\">Privacy Policy</a>\n",
                "        <a href=\"{r}section-contribute.html\">Contribute</a>\n",
            ),
            a = a,
            r = r,
        )
    } else {
        let r = eh(&root);
        format!(
            concat!(
                "        <a href=\"{r}privacy-security.html\">Privacy, licences and security</a>\n",
                "        <a href=\"{r}section-contribute.html\">Contribute</a>\n",
            ),
            r = r,
        )
    };
    write_doc_close(&mut out, &footer_links, spec.meta.commit_sha.as_deref());
    out
}

fn strip_leading_lead_paragraph(body_html: &str) -> &str {
    if let Some(rest) = body_html.strip_prefix("<p class=\"lead\">")
        && let Some((_, tail)) = rest.split_once("</p>")
    {
        return tail.strip_prefix('\n').unwrap_or(tail);
    }
    body_html
}

fn render_manual_home_intro(out: &mut String) {
    out.push_str(
        "        <p class=\"lead\"><strong>CurveBook</strong> is free, open-source desktop software for lab data tables, biostatistics, nonlinear curve fitting, and publication figures. Everything runs offline on macOS, Windows, and Linux with zero telemetry.</p>\n\
        <aside class=\"callout callout-note\" aria-label=\"Release status\">\n\
          <p><strong>Pre-1.0 release:</strong> The statistical, curve-fitting, and figure-export engines are ready for real research workflows while the desktop interface continues to be refined. If something looks wrong, please <a href=\"https://github.com/HauserGroup/curvebook/issues\">report an issue on GitHub</a>.</p>\n\
        </aside>\n\
        <section class=\"section-group\" aria-labelledby=\"how-projects-work\">\n\
          <h2 id=\"how-projects-work\" tabindex=\"-1\">How a CurveBook project is organized</h2>\n\
          <p>Every project stays linked across five sheet sections in the Project Navigator—edit a cell and downstream results, graphs, and layouts update automatically:</p>\n\
          <ul>\n\
            <li><strong>Data Tables:</strong> Structured sheets for your measurements, replicates, formulas, and non-destructive outlier exclusions.</li>\n\
            <li><strong>Info &amp; Notes:</strong> Study dates, protocol constants, and lab notes stored alongside your data.</li>\n\
            <li><strong>Results:</strong> Linked statistical tests, curve fits, assumption checks, and diagnostic tables.</li>\n\
            <li><strong>Graphs:</strong> Publication-ready plots with error bars, fitted curves, and significance brackets.</li>\n\
            <li><strong>Layouts:</strong> Multi-panel figures arranged at exact journal column widths for SVG, PDF, PNG, TIFF, Word, or PowerPoint export.</li>\n\
          </ul>\n\
        </section>\n\
        <section class=\"section-group\" aria-labelledby=\"quick-entry-paths\">\n\
          <h2 id=\"quick-entry-paths\" tabindex=\"-1\">Choose your track</h2>\n\
          <div class=\"manual-tracks\">\n\
            <section class=\"manual-track\" aria-labelledby=\"track-scientists\">\n\
              <p class=\"eyebrow\">Tier 1 Guides</p>\n\
              <h3 id=\"track-scientists\" tabindex=\"-1\">For Scientists</h3>\n\
              <p>Plain-language installation, tutorials, everyday lab workflows, and clear explanations of CurveBook's defaults and results.</p>\n\
              <ul class=\"manual-track-list\">\n\
                <li><a href=\"get-started.html\">Install CurveBook</a> — download installers, verify checksums, and launch the app.</li>\n\
                <li><a href=\"desktop-gui.html\">Your first curve fit</a> — fit a 4PL dose-response curve, inspect results, and export a figure.</li>\n\
                <li><a href=\"section-workflows.html\">Lab workflows</a> — step-by-step ANOVA, survival, qPCR, regression, and figure guides.</li>\n\
                <li><a href=\"defaults.html\">CurveBook's defaults &amp; why</a> — why Welch, FWER, 95% CI points, and profile CIs lead by default.</li>\n\
                <li><a href=\"interpreting-results.html\">Interpreting results</a> — reading effect sizes, compatibility intervals, exact <em>P</em> values, and S-values.</li>\n\
                <li><a href=\"mcp-for-beginners.html\">AI assistant for beginners</a> — connect Claude or ChatGPT to local lab files safely.</li>\n\
              </ul>\n\
            </section>\n\
            <section class=\"manual-track\" aria-labelledby=\"track-power-users\">\n\
              <p class=\"eyebrow\">Tier 2 Reference</p>\n\
              <h3 id=\"track-power-users\" tabindex=\"-1\">For Power Users &amp; Automation</h3>\n\
              <p>Keyboard-first workflows, complete statistical &amp; schema references, reproducible CLI/batch pipelines, and machine-readable registries.</p>\n\
              <ul class=\"manual-track-list\">\n\
                <li><a href=\"power-users.html\">Power-user guide</a> — shortcuts, templates, <code>.curvebook.d/</code> Git folders, pre-flight audits, and MCP.</li>\n\
                <li><a href=\"analyses.html\">Statistical &amp; fitting reference</a> — exhaustive methods, options, equations, and diagnostic checks.</li>\n\
                <li><a href=\"registry/defaults.html\">Defaults &amp; rationales registry</a> — compiled Rust/schema defaults and reviewer-ready wording.</li>\n\
                <li><a href=\"section-automation.html\">CLI, batch &amp; MCP</a> — <code>curvebook-cli</code>, <code>curvebook.batch.v1</code> recipes, <code>--control</code>, and MCP.</li>\n\
                <li><a href=\"registry/shortcuts.html\">Keyboard shortcuts</a> — auto-generated desktop actions and OS keybindings.</li>\n\
                <li><a href=\"az-index.html\">A–Z symbol index</a> — every command, analysis, equation, format, and setting key in one list.</li>\n\
              </ul>\n\
            </section>\n\
          </div>\n\
        </section>\n",
    );
}

fn render_article_heading_toc_body(spec: &PageSpec<'_>, out: &mut String) {
    let push_nl = |s: &str, out: &mut String| {
        out.push_str(s);
        if !s.is_empty() && !s.ends_with('\n') {
            out.push('\n');
        }
    };
    if spec.body_has_h1 {
        let (pre_h1, h1_opt, post_h1) = extract_leading_h1(spec.body_html);
        push_nl(pre_h1, out);
        match h1_opt {
            Some(h1_html) => push_nl(h1_html, out),
            None => {
                let _ = writeln!(out, "        <h1 id=\"page-title\" tabindex=\"-1\">{}</h1>", eh(spec.h1));
            }
        }
        render_toc(spec.toc_headings, out);
        push_nl(post_h1, out);
    } else {
        let _ = writeln!(out, "        <h1 id=\"page-title\" tabindex=\"-1\">{}</h1>", eh(spec.h1));
        render_toc(spec.toc_headings, out);
        if spec.rel_path == "index.html" {
            render_manual_home_intro(out);
            push_nl(strip_leading_lead_paragraph(spec.body_html), out);
        } else {
            push_nl(spec.body_html, out);
        }
    }
}

fn render_header(spec: &PageSpec<'_>, root: &str, assets: &str, out: &mut String) {
    if spec.meta.is_release_snapshot {
        write_main_site_header(out, assets, assets, &format!("{root}index.html"), true);
        return;
    }
    let (a, r) = (eh(assets), eh(root));
    let _ = write!(
        out,
        "    <header class=\"site-header\">\n      <div class=\"header-inner\">\n        <a class=\"wordmark\" href=\"{r}index.html\">\n          <img src=\"{a}images/curvebook.png\" width=\"32\" height=\"32\" alt=\"\">\n          <span>CurveBook <span class=\"wordmark-sub\">Manual</span></span>\n        </a>\n        <nav class=\"site-nav\" aria-label=\"Manual navigation\">\n"
    );
    let active = match spec.rel_path {
        "index.html" | "reference.html" | "support.html" | "az-index.html" => spec.rel_path,
        _ => spec.nav_group.map_or("index.html", NavGroup::nav_target),
    };
    for (label, target) in [
        ("Manual", "index.html"),
        ("Getting started", "section-get-started.html"),
        ("Reference", "reference.html"),
        ("Automation", "section-automation.html"),
        ("Support", "support.html"),
        ("A–Z index", "az-index.html"),
    ] {
        let cur = if target == active { " aria-current=\"page\"" } else { "" };
        let _ = writeln!(out, "          <a href=\"{r}{target}\"{cur}>{label}</a>");
    }
    out.push_str("        </nav>\n      </div>\n    </header>\n");
}

fn render_version_banner(spec: &PageSpec<'_>, root: &str, out: &mut String) {
    out.push_str("    <div class=\"version-banner\" role=\"note\" aria-label=\"Documentation version\">\n      <span>");
    if spec.meta.is_tagged_release {
        out.push_str("Documents ");
        push_html_escaped(&spec.meta.version_label, out);
    } else {
        out.push_str("Development build · main");
        if let Some(sha) = &spec.meta.commit_sha {
            let _ = write!(out, " @ <code>{}</code>", eh(short_commit_sha(sha)));
        }
    }
    if let Some(date) = &spec.meta.release_date {
        let _ = write!(out, " · {}", eh(date));
    }
    if !spec.meta.is_tagged_release {
        out.push_str(" · May describe features that are not in a release yet");
    }
    out.push_str("</span>\n");
    if spec.meta.is_release_snapshot {
        let r = eh(root);
        let all_versions = eh(&rel_href(spec.rel_path, "../index.html"));
        let _ = writeln!(
            out,
            "      <span class=\"version-banner-links\"><a href=\"{all_versions}\">All versions</a><span aria-hidden=\"true\">·</span><a href=\"{r}index.html\">Manual overview</a><span aria-hidden=\"true\">·</span><a href=\"{r}az-index.html\">A–Z index</a></span>"
        );
    }
    out.push_str("    </div>\n");
}

fn render_sidebar(spec: &PageSpec<'_>, root: &str, out: &mut String) {
    let r = eh(root);
    let (idx_cur, az_cur) = (
        if spec.rel_path == "index.html" { " aria-current=\"page\"" } else { "" },
        if spec.rel_path == "az-index.html" { " aria-current=\"page\"" } else { "" },
    );
    let _ = write!(
        out,
        "      <aside class=\"manual-sidebar\" aria-label=\"Manual sections\">\n        <nav class=\"sidebar-nav\" aria-label=\"Section navigation\">\n          <div class=\"sidebar-group\">\n            <p class=\"sidebar-group-title\">Manual</p>\n            <ul class=\"sidebar-list\">\n              <li><a href=\"{r}index.html\"{idx_cur}>Overview</a></li>\n              <li><a href=\"{r}az-index.html\"{az_cur}>A–Z index</a></li>\n            </ul>\n          </div>\n"
    );
    for group in spec.sidebar_groups {
        let target = group.group.nav_target();
        if group.sections.len() > 1 {
            let cur = if spec.rel_path == target { " aria-current=\"page\"" } else { "" };
            let _ = write!(
                out,
                "          <div class=\"sidebar-group\">\n            <p class=\"sidebar-group-title\"><a href=\"{r}{}\"{cur}>{}</a></p>\n            <ul class=\"sidebar-list\">\n",
                eh(target),
                eh(group.group.label())
            );
        } else {
            let _ = write!(
                out,
                "          <div class=\"sidebar-group\">\n            <p class=\"sidebar-group-title\">{}</p>\n            <ul class=\"sidebar-list\">\n",
                eh(group.group.label())
            );
        }
        for sec in &group.sections {
            let is_active = spec.active_section_id == Some(sec.id);
            let attr = if spec.rel_path == sec.href {
                " aria-current=\"page\""
            } else if is_active {
                " class=\"is-active\""
            } else {
                ""
            };
            let _ = write!(out, "              <li><a href=\"{r}{}\"{attr}>{}</a>", eh(&sec.href), eh(&sec.title));
            if is_active && sec.children.len() > 1 {
                out.push_str("\n                <ul class=\"sidebar-pages\">\n");
                for child in &sec.children {
                    let cur = if spec.rel_path == child.rel_path { " aria-current=\"page\"" } else { "" };
                    let _ = writeln!(out, "                  <li><a href=\"{r}{}\"{cur}>{}</a></li>", eh(&child.rel_path), eh(&child.title));
                }
                out.push_str("                </ul>\n              ");
            }
            out.push_str("</li>\n");
        }
        out.push_str("            </ul>\n          </div>\n");
    }
    out.push_str("        </nav>\n      </aside>\n");
}

fn render_breadcrumbs(spec: &PageSpec<'_>, root: &str, assets: &str, out: &mut String) {
    if !spec.meta.is_release_snapshot
        && (matches!(spec.rel_path, "index.html" | "reference.html" | "support.html")
            || (spec.rel_path.starts_with("section-") && spec.rel_path.ends_with(".html")))
    {
        return;
    }
    let (r, a) = (eh(root), eh(assets));
    out.push_str("        <nav class=\"breadcrumbs\" aria-label=\"Breadcrumb\" itemscope itemtype=\"https://schema.org/BreadcrumbList\">\n");
    let mut pos = 1usize;
    if spec.meta.is_release_snapshot {
        let _ = writeln!(
            out,
            "          <span itemprop=\"itemListElement\" itemscope itemtype=\"https://schema.org/ListItem\"><a itemprop=\"item\" href=\"{a}\"><span itemprop=\"name\">Home</span></a><meta itemprop=\"position\" content=\"{pos}\"></span>"
        );
        pos += 1;
        out.push_str("          <span aria-hidden=\"true\">/</span>\n");
        if spec.rel_path == "index.html" {
            let _ = writeln!(
                out,
                "          <span itemprop=\"itemListElement\" itemscope itemtype=\"https://schema.org/ListItem\"><span itemprop=\"name\" aria-current=\"page\">Manual</span><meta itemprop=\"position\" content=\"{pos}\"></span>\n        </nav>"
            );
            return;
        }
    }
    let _ = writeln!(
        out,
        "          <span itemprop=\"itemListElement\" itemscope itemtype=\"https://schema.org/ListItem\"><a itemprop=\"item\" href=\"{r}index.html\"><span itemprop=\"name\">Manual</span></a><meta itemprop=\"position\" content=\"{pos}\"></span>"
    );
    pos += 1;
    if let Some(sec_rel) = spec.section_rel_path
        && sec_rel != spec.rel_path
    {
        let _ = writeln!(
            out,
            "          <span aria-hidden=\"true\">/</span>\n          <span itemprop=\"itemListElement\" itemscope itemtype=\"https://schema.org/ListItem\"><a itemprop=\"item\" href=\"{r}{}\"><span itemprop=\"name\">{}</span></a><meta itemprop=\"position\" content=\"{pos}\"></span>",
            eh(sec_rel),
            eh(spec.section_title)
        );
        pos += 1;
    }
    let _ = writeln!(
        out,
        "          <span aria-hidden=\"true\">/</span>\n          <span itemprop=\"itemListElement\" itemscope itemtype=\"https://schema.org/ListItem\"><span itemprop=\"name\" aria-current=\"page\">{}</span><meta itemprop=\"position\" content=\"{pos}\"></span>\n        </nav>",
        eh(spec.title)
    );
}

fn render_toc(headings: &[TocHeading], out: &mut String) {
    let entries: Vec<&TocHeading> = headings.iter().filter(|h| matches!(h.level, 2 | 3)).collect();
    if entries.len() < 2 {
        return;
    }
    let (open, close) = if entries.len() > 8 {
        (
            "        <details class=\"toc\">\n          <summary class=\"toc-title\">On this page</summary>\n          <ul>\n",
            "          </ul>\n        </details>\n",
        )
    } else {
        (
            "        <nav class=\"toc\" aria-label=\"On this page\">\n          <p class=\"toc-title\">On this page</p>\n          <ul>\n",
            "          </ul>\n        </nav>\n",
        )
    };
    out.push_str(open);
    let (mut in_h2_li, mut in_sub_ul) = (false, false);
    for item in entries {
        if item.level == 3 && in_h2_li {
            if !in_sub_ul {
                out.push_str("\n              <ul>\n");
                in_sub_ul = true;
            }
            let _ = writeln!(out, "                <li><a href=\"#{}\">{}</a></li>", eh(&item.id), eh(&item.text));
            continue;
        }
        if in_sub_ul {
            out.push_str("              </ul>\n            </li>\n");
            (in_sub_ul, in_h2_li) = (false, false);
        } else if in_h2_li {
            out.push_str("</li>\n");
            in_h2_li = false;
        }
        let _ = write!(out, "            <li><a href=\"#{}\">{}</a>", eh(&item.id), eh(&item.text));
        if item.level == 2 {
            in_h2_li = true;
        } else {
            out.push_str("</li>\n");
        }
    }
    if in_sub_ul {
        out.push_str("              </ul>\n            </li>\n");
    } else if in_h2_li {
        out.push_str("</li>\n");
    }
    out.push_str(close);
}

fn render_pager(spec: &PageSpec<'_>, out: &mut String) {
    let prev = spec.prev.filter(|l| !l.label.eq_ignore_ascii_case(spec.title) && !l.label.eq_ignore_ascii_case(spec.h1));
    let next = spec.next.filter(|l| !l.label.eq_ignore_ascii_case(spec.title) && !l.label.eq_ignore_ascii_case(spec.h1));
    if prev.is_none() && next.is_none() {
        return;
    }
    out.push_str("        <nav class=\"pager\" aria-label=\"Previous and next pages\">\n");
    for (link, prefix, suffix) in [(prev, "← ", ""), (next, "", " →")] {
        match link {
            Some(t) => {
                let _ = writeln!(out, "          <a href=\"{}\">{prefix}{}{suffix}</a>", eh(&rel_href(spec.rel_path, &t.rel_path)), eh(&t.label));
            }
            None => out.push_str("          <span></span>\n"),
        }
    }
    out.push_str("        </nav>\n");
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManualSnapshotEntry {
    pub dir: String,
    pub label: String,
}

#[must_use]
pub fn render_manual_versions_index(latest_dir: &str, version_label: &str, available_snapshots: &[ManualSnapshotEntry]) -> String {
    let (target, canonical, mut out) = (format!("{latest_dir}/index.html"), super::seo::published_url("manual/"), String::with_capacity(2048));
    write_doc_open(
        &mut out,
        &DocHead {
            description: "Published versions of the CurveBook reference manual, linking to the latest manual and versioned release snapshots.",
            title: "Manual versions",
            title_suffix: " — CurveBook",
            assets: "../",
            robots: None,
            canonical_url: Some(&canonical),
            emit_social_meta: false,
            emit_agent_links: true,
            shell_class: "site-shell",
        },
    );
    write_main_site_header(&mut out, "../", "../", &target, true);
    let _ = writeln!(
        out,
        "    <main id=\"main\" tabindex=\"-1\">\n      <article class=\"overview doc-body\">\n        <nav class=\"breadcrumbs\" aria-label=\"Breadcrumb\" itemscope itemtype=\"https://schema.org/BreadcrumbList\">\n          <span itemprop=\"itemListElement\" itemscope itemtype=\"https://schema.org/ListItem\"><a itemprop=\"item\" href=\"../\"><span itemprop=\"name\">Home</span></a><meta itemprop=\"position\" content=\"1\"></span>\n          <span aria-hidden=\"true\">/</span>\n          <span itemprop=\"itemListElement\" itemscope itemtype=\"https://schema.org/ListItem\"><span itemprop=\"name\" aria-current=\"page\">Manual versions</span><meta itemprop=\"position\" content=\"2\"></span>\n        </nav>\n        <h1 id=\"page-title\" tabindex=\"-1\">CurveBook reference manual</h1>\n        <p class=\"lead\">Browse the live development manual for main, or open a published release snapshot.</p>\n        <p class=\"primary-action\"><a class=\"button primary\" href=\"{}\">Open latest manual ({}) <span aria-hidden=\"true\">→</span></a></p>",
        eh(&target),
        eh(version_label)
    );
    if !available_snapshots.is_empty() {
        out.push_str("        <h2>Published release snapshots</h2>\n        <ul>\n");
        for snap in available_snapshots {
            let (d, l) = (eh(&snap.dir), eh(&snap.label));
            let _ = writeln!(out, "          <li><a href=\"{d}/index.html\">{l}</a></li>");
        }
        out.push_str("        </ul>\n");
    } else {
        out.push_str("        <p>No release snapshots are included in this local build.</p>\n");
    }
    out.push_str("      </article>\n    </main>\n");
    write_doc_close(
        &mut out,
        concat!(
            "        <a href=\"../\">Home</a>\n",
            "        <a href=\"../statistical-methods.html\">Methods</a>\n",
            "        <a href=\"../automation.html\">Automation</a>\n",
            "        <a href=\"../verification.html\">Verification</a>\n",
            "        <a href=\"../faq.html\">FAQ</a>\n",
            "        <a href=\"../privacy.html\">Privacy Policy</a>\n",
        ),
        None,
    );
    out
}

#[must_use]
pub fn render_not_found_page(base_path: &str) -> String {
    let (b, mut out) = (eh(base_path), String::with_capacity(2560));
    write_doc_open(
        &mut out,
        &DocHead {
            description: "The requested CurveBook page could not be found. Return to the home page, online manual, or FAQ.",
            title: "Page not found (404)",
            title_suffix: " — CurveBook",
            assets: base_path,
            robots: Some("noindex"),
            canonical_url: None,
            emit_social_meta: false,
            emit_agent_links: false,
            shell_class: "site-shell",
        },
    );
    write_main_site_header(&mut out, base_path, base_path, &format!("{base_path}manual/latest/index.html"), false);
    let _ = write!(
        out,
        "    <main id=\"main\" tabindex=\"-1\">\n      <article class=\"overview doc-body\">\n        <p class=\"eyebrow\">HTTP 404</p>\n        <h1 id=\"page-title\" tabindex=\"-1\">Page not found.</h1>\n        <p class=\"lead\">The page you requested does not exist on the CurveBook site, or it moved when documentation URLs were updated.</p>\n        <div class=\"action-row\">\n          <a class=\"button primary\" href=\"{b}\">CurveBook home</a>\n          <a class=\"button secondary\" href=\"{b}manual/latest/get-started.html\">Get started <span aria-hidden=\"true\">→</span></a>\n        </div>\n        <h2>Helpful links</h2>\n        <ul>\n"
    );
    for (rel, link_html, desc) in [
        ("manual/latest/get-started.html", "Install CurveBook", "installers, checksums, and first run."),
        ("open-pzfx-files.html", "Open <code>.pzfx</code> and <code>.prism</code> files", "inspect tables and export to CSV."),
        ("faq.html", "FAQ and quick facts", "licence, platforms, formats, and offline guarantees."),
        ("manual/latest/az-index.html", "A–Z index", "every command, analysis, and format in one list."),
    ] {
        let _ = writeln!(out, "          <li><a href=\"{b}{rel}\">{link_html}</a> — {desc}</li>");
    }
    out.push_str("          <li><a href=\"https://github.com/HauserGroup/curvebook\">GitHub repository <span aria-hidden=\"true\">↗</span></a> — source code, issue tracker, and contributor documentation.</li>\n        </ul>\n      </article>\n    </main>\n");
    write_doc_close(
        &mut out,
        &format!(
            concat!(
                "        <a href=\"{b}\">Home</a>\n",
                "        <a href=\"{b}statistical-methods.html\">Methods</a>\n",
                "        <a href=\"{b}automation.html\">Automation</a>\n",
                "        <a href=\"{b}verification.html\">Verification</a>\n",
                "        <a href=\"{b}faq.html\">FAQ</a>\n",
                "        <a href=\"{b}privacy.html\">Privacy Policy</a>\n",
            ),
            b = b,
        ),
        None,
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::docs_site::markdown::{IdentityResolver, TocHeading, render_markdown};

    #[test]
    fn manual_versions_index_escaping_toc_placement_and_release_banners() {
        let idx = render_manual_versions_index(
            "latest",
            "main — development build",
            &[ManualSnapshotEntry { dir: String::from("v0.1"), label: String::from("v0.1 — v0.1.0") }],
        );
        assert!(
            !idx.contains("name=\"robots\"")
                && !idx.contains("http-equiv=\"refresh\"")
                && idx.contains("<link rel=\"canonical\" href=\"https://curvebook.org/manual/\">")
                && idx.contains("href=\"latest/index.html\"")
                && idx.contains("href=\"v0.1/index.html\"")
                && idx.contains("itemtype=\"https://schema.org/BreadcrumbList\"")
                && idx.contains("href=\"../\"><span itemprop=\"name\">Home</span></a><meta itemprop=\"position\" content=\"1\">")
                && idx.contains("aria-current=\"page\">Manual versions</span><meta itemprop=\"position\" content=\"2\">")
                && !idx.contains("og:image")
        );
        assert!(render_not_found_page("/curvebook/\" onclick=\"x/").contains("&quot; onclick=&quot;x"));

        let dev_meta = SiteMeta {
            version_label: "v0.1.0".into(),
            commit_sha: Some("0123456789abcdef0123456789abcdef01234567".into()),
            release_date: Some("2026-11-26".into()),
            is_release_snapshot: false,
            is_tagged_release: false,
        };
        let ren = render_markdown("Intro.\n\n# CLI (`curvebook-cli`) {#custom}\n\n## Opts\n\n### Global\n\n## Cmds\n", &IdentityResolver);
        let page = render_page(&PageSpec {
            title: "CLI",
            description: "CLI",
            rel_path: "automation/cli.html",
            section_title: "Auto",
            section_rel_path: Some("sec\" onclick=\"x.html"),
            nav_group: Some(NavGroup::Automation),
            active_section_id: Some("automation"),
            sidebar_groups: &[],
            h1: "CLI",
            toc_headings: &ren.headings,
            body_html: &ren.html,
            body_has_h1: true,
            prev: None,
            next: None,
            meta: &dev_meta,
        });
        assert!(
            page.contains("sec&quot; onclick=&quot;x.html")
                && page.contains(
                    "Development build · main @ <code>0123456789</code> · 2026-11-26 · May describe features that are not in a release yet"
                )
                && page.contains("aria-label=\"Manual navigation\"")
                && !page.contains("aria-label=\"Main navigation\"")
        );
        let (p0, p1, p2) = (page.find("<p>Intro.</p>").unwrap(), page.find("<h1 id=\"custom\"").unwrap(), page.find("<nav class=\"toc\"").unwrap());
        assert!(p0 < p1 && p1 < p2 && page.contains("<ul>\n                <li><a href=\"#global\">Global</a></li>\n              </ul>"));

        let many: Vec<TocHeading> = (1..=9).map(|n| TocHeading { level: 2, id: format!("h-{n}"), text: format!("H {n}") }).collect();
        let tag_meta = SiteMeta { is_tagged_release: true, is_release_snapshot: true, ..dev_meta };
        let page_c = render_page(&PageSpec {
            title: "C",
            description: "C",
            rel_path: "registry/commands.html",
            section_title: "Auto",
            section_rel_path: None,
            nav_group: Some(NavGroup::Automation),
            active_section_id: None,
            sidebar_groups: &[],
            h1: "C",
            toc_headings: &many,
            body_html: "<h2 id=\"h-1\">H</h2>",
            body_has_h1: false,
            prev: None,
            next: None,
            meta: &tag_meta,
        });
        assert!(
            page_c.contains("<details class=\"toc\">")
                && !page_c.contains("<details open")
                && page_c.contains("Documents v0.1.0 · 2026-11-26")
                && page_c.contains("aria-label=\"Main navigation\"")
                && page_c.contains("<a href=\"../index.html\" aria-current=\"page\">Documentation</a>")
                && page_c.contains("<a href=\"../../../\">Home</a>")
                && page_c.contains("<a href=\"../../../open-pzfx-files.html\">.pzfx &amp; .prism</a>")
                && page_c.contains("<a href=\"../../../tutorials.html\">Tutorials</a>")
                && page_c.contains("<a href=\"../../../releases.html\">Releases</a>")
                && page_c.contains("href=\"../../index.html\">All versions</a>")
                && page_c.contains("href=\"../az-index.html\">A–Z index</a>")
                && page_c.contains("href=\"../../../releases.xml\"")
                && page_c.contains("placeholder=\"Search docs…\"")
                && page_c.contains("<a href=\"../../../statistical-methods.html\">Methods</a>")
                && page_c.contains("<a href=\"../../../automation.html\">Automation</a>")
                && page_c.contains("<a href=\"../../../verification.html\">Verification</a>")
                && page_c.contains("<a href=\"../../../faq.html\">FAQ</a>")
                && page_c.contains("href=\"../../../\"><span itemprop=\"name\">Home</span></a><meta itemprop=\"position\" content=\"1\">")
                && page_c.contains("href=\"../index.html\"><span itemprop=\"name\">Manual</span></a><meta itemprop=\"position\" content=\"2\">")
                && page_c.contains("aria-current=\"page\">C</span><meta itemprop=\"position\" content=\"3\">")
                && !page_c.contains("header-utility")
        );
        let manual_home = render_page(&PageSpec {
            title: "Manual",
            description: "Manual",
            rel_path: "index.html",
            section_title: "Manual",
            section_rel_path: None,
            nav_group: None,
            active_section_id: None,
            sidebar_groups: &[],
            h1: "Manual",
            toc_headings: &[],
            body_html: "",
            body_has_h1: false,
            prev: None,
            next: None,
            meta: &tag_meta,
        });
        assert!(
            manual_home.contains("href=\"../../\"><span itemprop=\"name\">Home</span></a><meta itemprop=\"position\" content=\"1\">")
                && manual_home.contains("aria-current=\"page\">Manual</span><meta itemprop=\"position\" content=\"2\">")
                && manual_home.contains("href=\"../index.html\">All versions</a>")
                && manual_home.contains("For Scientists")
                && manual_home.contains("For Power Users &amp; Automation")
                && manual_home.contains("<strong>Pre-1.0 release:</strong>")
                && !manual_home.contains("<strong>Public Beta:</strong>")
        );
        let section_page = render_page(&PageSpec {
            title: "Example workflows",
            description: "Workflows",
            rel_path: "section-workflows.html",
            section_title: "Example workflows",
            section_rel_path: Some("section-workflows.html"),
            nav_group: Some(NavGroup::GettingStarted),
            active_section_id: Some("workflows"),
            sidebar_groups: &[],
            h1: "Example workflows",
            toc_headings: &[],
            body_html: "",
            body_has_h1: false,
            prev: None,
            next: None,
            meta: &tag_meta,
        });
        assert!(
            section_page.contains("href=\"../../\"><span itemprop=\"name\">Home</span></a><meta itemprop=\"position\" content=\"1\">")
                && section_page.contains("href=\"index.html\"><span itemprop=\"name\">Manual</span></a><meta itemprop=\"position\" content=\"2\">")
                && section_page.contains("aria-current=\"page\">Example workflows</span><meta itemprop=\"position\" content=\"3\">")
                && !section_page.contains("schema.org/TechArticle")
        );
        let wf_page = render_page(&PageSpec {
            title: "Dose-response 4PL",
            description: "Fit a 4PL curve",
            rel_path: "workflows/dose-response-curve-ec50.html",
            section_title: "Example workflows",
            section_rel_path: Some("section-workflows.html"),
            nav_group: Some(NavGroup::GettingStarted),
            active_section_id: Some("workflows"),
            sidebar_groups: &[],
            h1: "Dose-response 4PL",
            toc_headings: &[],
            body_html: "",
            body_has_h1: false,
            prev: None,
            next: None,
            meta: &tag_meta,
        });
        assert!(
            wf_page.contains("itemtype=\"https://schema.org/TechArticle\"")
                && wf_page.contains("<meta itemprop=\"headline\" content=\"Dose-response 4PL\">")
                && wf_page
                    .contains("<meta itemprop=\"url\" content=\"https://curvebook.org/manual/latest/workflows/dose-response-curve-ec50.html\">")
        );
    }
}
