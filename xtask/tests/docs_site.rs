//! End-to-end regression tests for `cargo xtask docs-site` (`R12.1`, `R12.4`).

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

static TEST_SEQ: AtomicU64 = AtomicU64::new(0);
static SIM_REPO_TEMPLATE: OnceLock<Result<SimRepoTemplate, String>> = OnceLock::new();

struct SimRepoTemplate {
    files: Vec<(PathBuf, Vec<u8>)>,
}

impl SimRepoTemplate {
    fn shared() -> Result<&'static Self, String> {
        SIM_REPO_TEMPLATE.get_or_init(Self::build_from_workspace).as_ref().map_err(Clone::clone)
    }

    fn build_from_workspace() -> Result<Self, String> {
        let root = workspace_root()?;
        let mut files = Vec::new();
        for file in ["AGENTS.md", "CITATION.cff", "NOTICE", "README.md", "SECURITY.md", "Cargo.toml"] {
            files.push((PathBuf::from(file), fs::read(root.join(file)).map_err(|e| format!("read {file}: {e}"))?));
        }
        let mut docs_paths = Vec::new();
        for entry in sorted_entries(&root.join("docs"))? {
            let name = entry.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if entry.is_file() && !matches!(name, "STATUS.md" | "gui-workflows.md") {
                docs_paths.push(Path::new("docs").join(name));
            } else if entry.is_dir() && matches!(name, "images" | "schemas" | "release" | "reference" | "evidence") {
                collect_rel_files(&root, &entry, &mut docs_paths)?;
            }
        }
        let mut needed_assets = BTreeSet::new();
        for rel in &docs_paths {
            let s = rel.to_string_lossy().replace('\\', "/");
            if s.starts_with("docs/images/") {
                needed_assets.insert(s);
            }
            files.push((rel.clone(), fs::read(root.join(rel)).map_err(|e| format!("read {}: {e}", rel.display()))?));
        }
        let assets_md = fs::read_to_string(root.join("ASSETS.md")).map_err(|e| e.to_string())?;
        let (filtered_assets, transitive) = filter_assets_md(&assets_md, &needed_assets);
        files.push((PathBuf::from("ASSETS.md"), filtered_assets.into_bytes()));
        let attr_md = fs::read_to_string(root.join("ATTRIBUTION.md")).map_err(|e| e.to_string())?;
        files.push((PathBuf::from("ATTRIBUTION.md"), filter_table(&attr_md, &transitive).into_bytes()));
        for rel in transitive.into_iter().filter(|r| r.starts_with("assets/")) {
            files.push((PathBuf::from(&rel), fs::read(root.join(&rel)).map_err(|e| format!("read {rel}: {e}"))?));
        }
        Ok(Self { files })
    }

    fn materialize_into(&self, dst_root: &Path) -> Result<(), String> {
        for (rel, bytes) in &self.files {
            let dst = dst_root.join(rel);
            if let Some(p) = dst.parent() {
                fs::create_dir_all(p).map_err(|e| e.to_string())?;
            }
            fs::write(&dst, bytes).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

fn sorted_entries(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let mut out: Vec<_> = fs::read_dir(dir).map_err(|e| e.to_string())?.filter_map(Result::ok).map(|e| e.path()).collect();
    out.sort();
    Ok(out)
}

fn collect_rel_files(root: &Path, dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    for p in sorted_entries(dir)? {
        if p.is_dir() {
            collect_rel_files(root, &p, out)?;
        } else if p.is_file() {
            out.push(p.strip_prefix(root).map_err(|e| e.to_string())?.to_path_buf());
        }
    }
    Ok(())
}

fn parse_table_row(line: &str) -> Option<(&str, &str, &str)> {
    let cells: Vec<&str> = line.trim().strip_prefix('|')?.strip_suffix('|')?.split('|').map(str::trim).collect();
    let [asset, _, src, lic, ..] = cells.as_slice() else { return None };
    let path = asset.strip_prefix('`')?.strip_suffix('`')?.trim();
    (!path.is_empty()).then_some((path, src, lic))
}

fn filter_assets_md(assets_md: &str, seed: &BTreeSet<String>) -> (String, BTreeSet<String>) {
    let mut refs_by: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for line in assets_md.lines() {
        if let Some((path, src, lic)) = parse_table_row(line) {
            let mut refs = Vec::new();
            for cell in [src, lic] {
                let mut rest = cell;
                while let Some((_, a)) = rest.split_once('`') {
                    let Some((tok, tail)) = a.split_once('`') else { break };
                    if tok.trim().contains('/') {
                        refs.push(tok.trim().to_owned());
                    }
                    rest = tail;
                }
            }
            refs_by.insert(path.to_owned(), refs);
        }
    }
    let (mut needed, mut q) = (seed.clone(), seed.iter().cloned().collect::<Vec<_>>());
    while let Some(p) = q.pop() {
        for parent in refs_by.get(&p).into_iter().flatten() {
            if needed.insert(parent.clone()) {
                q.push(parent.clone());
            }
        }
    }
    (filter_table(assets_md, &needed), needed)
}

fn filter_table(md: &str, keep: &BTreeSet<String>) -> String {
    md.lines().filter(|l| parse_table_row(l).is_none_or(|(p, _, _)| keep.contains(p))).map(|l| format!("{l}\n")).collect()
}

fn workspace_root() -> Result<PathBuf, String> {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().map(Path::to_path_buf).ok_or_else(|| String::from("no workspace root"))
}

struct ScratchDir {
    path: PathBuf,
}
impl ScratchDir {
    fn new(root: &Path, label: &str) -> Result<Self, String> {
        let dir =
            root.join("target/r12-docs-site-tests").join(format!("{label}-{}-{}", std::process::id(), TEST_SEQ.fetch_add(1, Ordering::Relaxed)));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        Ok(Self { path: dir })
    }
}
impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn run_xtask(cwd: &Path, args: &[&str]) -> Result<Output, String> {
    Command::new(env!("CARGO_BIN_EXE_xtask")).current_dir(cwd).env("CURVEBOOK_DOCS_SITE_ROOT", cwd).args(args).output().map_err(|e| e.to_string())
}

fn run_xtask_ok(cwd: &Path, args: &[&str]) -> Result<Output, String> {
    let out = run_xtask(cwd, args)?;
    assert!(
        out.status.success(),
        "xtask {args:?} failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    Ok(out)
}

fn run_xtask_fail(cwd: &Path, args: &[&str], needle: &str) -> Result<(), String> {
    let out = run_xtask(cwd, args)?;
    assert!(!out.status.success(), "expected xtask {args:?} to fail");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(needle.is_empty() || stderr.contains(needle), "expected `{needle}` in stderr:\n{stderr}");
    Ok(())
}

/// Overwrite guide sources with minimal Tier 2 stubs. Guides must exist (CB-1142), and stubs keep a
/// stubbed `analyses.md` from leaving broken cross-page fragments.
fn stub_guides(paths: impl IntoIterator<Item = PathBuf>) -> Result<(), String> {
    for p in paths {
        let title = p.file_stem().and_then(|s| s.to_str()).unwrap_or("Guide").to_owned();
        fs::write(&p, format!("# {title}\n\n<!-- Audience: Tier 2 Technical Reference (reference) -->\n\nRef.\n")).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn collect_html_map(base: &Path) -> Result<BTreeMap<String, String>, String> {
    let (mut files, mut map) = (Vec::new(), BTreeMap::new());
    collect_rel_files(base, base, &mut files)?;
    for rel in files.into_iter().filter(|r| r.extension().and_then(|e| e.to_str()) == Some("html")) {
        map.insert(rel.to_string_lossy().replace('\\', "/"), fs::read_to_string(base.join(&rel)).map_err(|e| e.to_string())?);
    }
    Ok(map)
}

#[test]
fn docs_site_check_passes_and_output_is_deterministic() -> Result<(), String> {
    let root = workspace_root()?;
    let (out_a, out_b) = (ScratchDir::new(&root, "det-a")?, ScratchDir::new(&root, "det-b")?);
    run_xtask_ok(&root, &["docs-site", "--check", "--output", out_a.path.to_str().ok_or("utf8")?])?;
    run_xtask_ok(&root, &["docs-site", "--output", out_b.path.to_str().ok_or("utf8")?])?;
    let (map_a, map_b) = (collect_html_map(&out_a.path)?, collect_html_map(&out_b.path)?);
    assert_eq!(map_a, map_b, "docs-site HTML must be byte-for-byte deterministic");

    for key in [
        "index.html",
        "reference.html",
        "support.html",
        "az-index.html",
        "analyses.html",
        "section-workflows.html",
        "workflows/convert-pzfx-files-to-csv.html",
        "workflows/one-way-anova-tukey-export.html",
        "workflows/dose-response-curve-ec50.html",
        "workflows/kaplan-meier-survival-log-rank.html",
        "workflows/make-a-publication-figure.html",
        "using-the-app.html",
        "section-using-the-app.html",
        "defaults.html",
        "power-users.html",
        "automation/mcp.html",
        "automation/cli.html",
        "automation/control-and-batch.html",
        "registry/commands.html",
        "registry/defaults.html",
        "registry/shortcuts.html",
        "registry/mcp-tools.html",
        "registry/cli.html",
        "registry/equations.html",
        "registry/tables.html",
        "registry/graphs.html",
        "registry/formats.html",
    ] {
        assert!(map_a.contains_key(key), "missing `{key}`");
    }
    assert!(!map_a.keys().any(|k| k.starts_with("contribute/")) && !map_a.contains_key("ROADMAP.html") && !map_a.contains_key("STATUS.html"));

    let contrib = &map_a["section-contribute.html"];
    for p in ["AGENTS.md", "docs/architecture.md", "docs/development.md", "docs/extending.md", "docs/ci.md", "docs/release/releasing.md"] {
        assert!(contrib.contains(&format!("https://github.com/HauserGroup/curvebook/blob/main/{p}")));
    }
    let home = &map_a["index.html"];
    for s in [
        "class=\"site-shell is-manual\"",
        "class=\"manual-sidebar\"",
        "Start Here",
        "For Scientists",
        "For Power Users &amp; Automation",
        "Pre-1.0 release:",
        "Development build · main",
        "1 page",
        "href=\"section-concepts.html\"",
    ] {
        assert!(home.contains(s), "index.html missing `{s}`");
    }
    for bad in ["desktop-window", "title-bar", ">1 pages<", "class=\"breadcrumbs\"", "class=\"pager\""] {
        assert!(!home.contains(bad), "index.html contains `{bad}`");
    }
    assert!(map_a["fitting.html"].contains("href=\"#hougaard-skewness-g1\">Hougaard Skewness (g1)</a>"));
    assert!(map_a["automation/control-and-batch.html"].contains("https://github.com/HauserGroup/curvebook/blob/main/docs/command-ids.md"));
    assert!(map_a["az-index.html"].contains("class=\"az-letters\"") && !map_a["az-index.html"].contains("class=\"toc\""));
    assert!(map_a["tables.html"].contains("<td><code>||</code>, <code>OR</code></td>"));
    assert!(map_a["glossary.html"].contains("<span class=\"math\">") && !map_a["glossary.html"].contains("$\\text{AIC}_c$"));
    // CB-1994 & CB-1995: Real <details>/<summary> blocks and \mid/\top math symbols render cleanly.
    assert!(
        map_a["analyses/column.html"].contains("<details>\n<summary>Automation (CLI &amp; JSON options)</summary>")
            && !map_a["analyses/column.html"].contains("&lt;details&gt;")
            && !map_a["analyses/column.html"].contains("&lt;summary&gt;")
    );
    assert!(map_a["analyses/xy-regression.html"].contains("P(Y=1 ∣ X)") && !map_a["analyses/xy-regression.html"].contains("P(Y=1 mid X)"));
    assert!(map_a["analyses/multivariate.html"].contains("<sup>⊤</sup>") && !map_a["analyses/multivariate.html"].contains("<sup>top</sup>"));
    assert!(map_a["desktop-gui.html"].contains("<figure class=\"doc-figure\">"));
    assert!(map_a["desktop-gui.html"].contains("href=\"using-the-app.html\""));
    assert!(map_a["using-the-app.html"].contains("id=\"workspace-layout\"") && map_a["using-the-app.html"].contains("id=\"capability-map\""));
    assert!(
        map_a["registry/shortcuts.html"].contains("id=\"desktop-ui-shortcuts\"")
            && map_a["registry/shortcuts.html"].contains("id=\"shortcut-ui-palette-open\"")
            && map_a["registry/shortcuts.html"].contains("id=\"all-ui-commands\"")
    );
    let eq = &map_a["registry/equations.html"];
    assert!(
        eq.contains("<span class=\"math-frac\">")
            && eq.contains("<span class=\"math-text\">Bottom</span> + <span class=\"math-frac\">")
            && eq.contains("1e-30")
    );
    assert!(map_a["registry/graphs.html"].contains("id=\"graph-layout-features\""));
    assert!(
        map_a["registry/defaults.html"].contains("id=\"default-welch_unpaired\"")
            && map_a["registry/defaults.html"].contains("252 × 180 pt")
            && map_a["registry/defaults.html"].contains("174 × 120 mm")
    );
    Ok(())
}

#[test]
fn docs_site_check_rejects_absent_and_partial_analyses_md() -> Result<(), String> {
    let root = workspace_root()?;
    let sb = ScratchDir::new(&root, "partial")?;
    SimRepoTemplate::shared()?.materialize_into(&sb.path)?;
    for f in ["analyses.md", "fitting.md"] {
        let p = sb.path.join("docs/reference").join(f);
        if p.exists() {
            fs::remove_file(p).map_err(|e| e.to_string())?;
        }
    }
    let analyses_dir = sb.path.join("docs/reference/analyses");
    if analyses_dir.exists() {
        fs::remove_dir_all(&analyses_dir).map_err(|e| e.to_string())?;
    }
    // CB-1142: a missing guide source fails the build instead of publishing a placeholder page.
    let out1 = ScratchDir::new(&root, "absent-out")?;
    run_xtask_fail(&sb.path, &["docs-site", "--check", "--output", out1.path.to_str().ok_or("utf8")?], "required Markdown source")?;
    SimRepoTemplate::shared()?.materialize_into(&sb.path)?;
    stub_guides(std::iter::once(sb.path.join("docs/reference/fitting.md")).chain(sorted_entries(&analyses_dir)?))?;

    fs::write(
        sb.path.join("docs/reference/analyses.md"),
        "# Statistical Analyses\n\n<!-- Audience: Tier 2 Technical Reference (reference) -->\n\n## Two-Group Comparison {#analysis-two-group-comparison}\n\nDetails.\n",
    )
    .map_err(|e| e.to_string())?;
    run_xtask_ok(&sb.path, &["docs-site", "--sitemap"])?;
    let out2 = ScratchDir::new(&root, "partial-out")?;
    run_xtask_fail(&sb.path, &["docs-site", "--check", "--output", out2.path.to_str().ok_or("utf8")?], "silent fallback")?;
    Ok(())
}

#[test]
fn docs_site_release_snapshot_pages_stage_and_negative_gates() -> Result<(), String> {
    let root = workspace_root()?;
    let sb = ScratchDir::new(&root, "snapshot-sim")?;
    let sim = &sb.path;
    SimRepoTemplate::shared()?.materialize_into(sim)?;
    let ref_dir = sim.join("docs/reference");
    fs::create_dir_all(&ref_dir).map_err(|e| e.to_string())?;
    let cite_ref = curvebook_doc::CURVEBOOK_CITATION.plain_text_reference(None);
    let cite_bib = curvebook_doc::CURVEBOOK_CITATION.bibtex(None);
    let get_started_stub = format!(
        "# Get Started\n\n<!-- Audience: Tier 1 Scientist Guide (how-to) -->\n\nSee [MCP](../mcp-for-beginners.md).\n\n## macOS {{#install-macos}}\n\nNotes.\n\n## Linux {{#install-linux}}\n\nNotes.\n\n## FreeBSD {{#install-freebsd}}\n\nNotes.\n\n## Verify {{#verifying-downloads}}\n\nChecksums.\n\n## Cite {{#how-to-cite}}\n\nSee CITATION.cff.\n\n> {cite_ref}\n\n```bibtex\n{cite_bib}\n```\n"
    );
    for (name, body) in [
        ("get-started", get_started_stub.as_str()),
        (
            "desktop-gui",
            "# Desktop GUI\n\n<!-- Audience: Tier 1 Scientist Guide (tutorial) -->\n\nSee [Using the app](using-the-app.md) and [Commands](../commands.md).\n\n## Show the curve {#show-the-curve}\n\nCurve.\n",
        ),
        (
            "using-the-app",
            "# Using the app\n\n<!-- Audience: Tier 2 Technical Reference (reference) -->\n\nSee [Shortcuts](registry/shortcuts.html).\n",
        ),
        (
            "concepts",
            "# Concepts\n\n<!-- Audience: Tier 2 Technical Reference (explanation) -->\n\nSee [Tables](tables.md).\n\n## Number formatting and *P*-value conventions {#number-and-pvalue-formatting}\n\nExact P values.\n",
        ),
        (
            "tables",
            "# Tables\n\n<!-- Audience: Tier 2 Technical Reference (reference) -->\n\nSee [Files](files.md).\n\n## Archetypes {#table-archetypes}\n\nXY.\n",
        ),
        (
            "fitting",
            "# Fitting\n\n<!-- Audience: Tier 2 Technical Reference (reference) -->\n\nSee [Equations](registry/equations.html#eq-michaelis_menten).\n",
        ),
        (
            "graphs",
            "# Graphs\n\n<!-- Audience: Tier 2 Technical Reference (reference) -->\n\n![Shot](../images/workspace-split-fit.png)\n\n## Families {#graph-families}\n\nPlots.\n\n## Scales {#axis-scales}\n\nLinear, Log10, Log2, Ln, Logit, Probit, Reciprocal, Symlog10, Asinh.\n\n## Layouts {#page-layouts}\n\nPanels.\n\n## Export {#export-capabilities}\n\nSVG.\n",
        ),
        (
            "files",
            "# Files\n\n<!-- Audience: Tier 2 Technical Reference (reference) -->\n\nSee [Batch](../schemas/batch-v1.schema.json).\n\n## Native {#native-formats}\n\nArchives.\n\n## Unpacked {#unpacked-dir}\n\nFolders.\n",
        ),
        (
            "settings",
            "# Settings\n\n<!-- Audience: Tier 2 Technical Reference (reference) -->\n\nSee [Prefs](../schemas/preferences.schema.json): `version`, `locale`, `theme`, `shortcuts`, `shortcuts_reset`, `workspace_layout`, `ui_scale`, `compact_toolbar`, `alt_selects_menu_bar`, `display_ppi_override`, `recent_items`, `descriptive_stats_default`, `export_figure_default`, `import_wizard_preset`.\n\n## Storage {#storage-paths}\n\nPaths.\n\n## Keyboard shortcuts {#keyboard-shortcuts}\n\nShortcuts.\n",
        ),
        (
            "privacy-security",
            "# Privacy\n\n<!-- Audience: Tier 2 Technical Reference (explanation) -->\n\nSee [Security](../../SECURITY.md).\n\n## Releases {#pages-and-releases}\n\nAttestations.\n\n## Clean-room {#clean-room}\n\nPolicy.\n",
        ),
        (
            "troubleshooting",
            "# Troubleshooting\n\n<!-- Audience: Tier 2 Technical Reference (how-to) -->\n\n## Known Issues {#known-issues}\n\n### MCP {#mcp-connection}\n\nCheck.\n\n### FUSE {#linux-fuse}\n\nExtract.\n",
        ),
        (
            "glossary",
            "# Glossary\n\n<!-- Audience: Tier 2 Technical Reference (reference) -->\n\n## Reactive DAG {#term-reactive-dag}\n\nRecomputes.\n",
        ),
    ] {
        fs::write(ref_dir.join(format!("{name}.md")), body).map_err(|e| e.to_string())?;
    }
    let mut analyses = String::from("# Analyses\n\n<!-- Audience: Tier 2 Technical Reference (reference) -->\n\n");
    for desc in curvebook_doc::analysis::ALL_ANALYSIS_DESCRIPTORS {
        if desc.id != curvebook_doc::analysis::AnalysisKindId::ImportedSnapshot {
            analyses.push_str(&format!("## {} {{#analysis-{}}}\n\nRef.\n\n", desc.slug, desc.slug));
        }
    }
    stub_guides(sorted_entries(&ref_dir.join("analyses"))?)?;
    fs::write(ref_dir.join("analyses.md"), analyses).map_err(|e| e.to_string())?;
    for spec in curvebook_ui_egui::MANUAL_TOPIC_URLS {
        let src = sim.join(spec.source_doc);
        if src.is_file() {
            let mut body = fs::read_to_string(&src).map_err(|e| e.to_string())?;
            let marker = format!("{{#{}}}", spec.anchor);
            if !body.contains(&marker) {
                body.push_str(&format!("\n## {} {marker}\n\nRef.\n", spec.anchor));
                fs::write(&src, body).map_err(|e| e.to_string())?;
            }
        }
    }

    for args in [
        &["init"][..],
        &["config", "user.email", "t@cb.invalid"],
        &["config", "user.name", "CB"],
        &["add", "."],
        &["commit", "-m", "init"],
        &["tag", "v0.1.0-alpha.2"],
    ] {
        assert!(Command::new("git").current_dir(sim).args(args).output().map_err(|e| e.to_string())?.status.success());
    }
    let head_sha =
        String::from_utf8_lossy(&Command::new("git").current_dir(sim).args(["rev-parse", "HEAD"]).output().map_err(|e| e.to_string())?.stdout)
            .trim()
            .to_owned();

    let manual_out = sim.join("target/docs-manual");
    run_xtask_ok(sim, &["docs-site", "--release", "0.1.0-alpha.2", "--check"])?;
    assert!(!sim.join("docs/manual").exists());
    let manifest = fs::read_to_string(manual_out.join("v0.1/manifest.json")).map_err(|e| e.to_string())?;
    assert!(manifest.contains(&head_sha) && fs::read_to_string(manual_out.join("latest/manifest.json")).map_err(|e| e.to_string())? == manifest);
    assert!(fs::read_to_string(manual_out.join("v0.1/index.html")).map_err(|e| e.to_string())?.contains("Documents v0.1.0-alpha.2"));
    assert!(fs::read_to_string(manual_out.join("_root/sitemap.xml")).map_err(|e| e.to_string())?.contains("/manual/latest/index.html"));
    assert!(!sim.join("docs/sitemap.xml").exists() && !sim.join("docs/llms-full.txt").exists());

    let (m_str, p_str) = (manual_out.to_str().ok_or("utf8")?, sim.join("target/check-p").to_str().ok_or("utf8")?.to_owned());
    fs::write(manual_out.join("v0.1/manifest.json"), manifest.replace(&head_sha, &"0".repeat(40))).map_err(|e| e.to_string())?;
    run_xtask_fail(sim, &["docs-site", "--check", "--manual-dir", m_str, "--output", &p_str], "does not match release tag")?;
    fs::write(manual_out.join("v0.1/manifest.json"), &manifest).map_err(|e| e.to_string())?;

    fs::create_dir_all(sim.join("docs/manual/latest")).map_err(|e| e.to_string())?;
    fs::write(sim.join("docs/manual/latest/index.html"), "<html></html>").map_err(|e| e.to_string())?;
    run_xtask_fail(sim, &["docs-site", "--check", "--manual-dir", m_str, "--output", &p_str], "must not be committed under docs/manual/")?;
    fs::remove_dir_all(sim.join("docs/manual")).map_err(|e| e.to_string())?;

    fs::write(sim.join("docs/llms-full.txt"), "# stale\n").map_err(|e| e.to_string())?;
    run_xtask_fail(sim, &["docs-site", "--check", "--manual-dir", m_str, "--output", &p_str], "must not be committed under docs/")?;
    fs::remove_file(sim.join("docs/llms-full.txt")).map_err(|e| e.to_string())?;

    assert!(sim.join("docs/get-started.html").is_file() && !sim.join("docs/troubleshooting.html").exists());
    let manual_index = fs::read_to_string(manual_out.join("index.html")).map_err(|e| e.to_string())?;
    assert!(!manual_index.contains("name=\"robots\""));
    assert!(!manual_index.to_ascii_lowercase().contains("refresh"), "manual/index.html must not redirect");
    assert!(manual_index.contains("<link rel=\"canonical\" href=\"https://curvebook.org/manual/\">"));
    assert!(manual_index.contains("href=\"latest/index.html\"") && manual_index.contains("href=\"v0.1/index.html\""));

    let ci_manual = sim.join("target/ci-manual");
    let ci_str = ci_manual.to_str().ok_or("utf8")?;
    run_xtask_ok(sim, &["docs-site", "--build-manual", ci_str, "--check"])?;
    let staged = sim.join("_site");
    let st = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .current_dir(sim)
        .args(["pages-stage", "--manual-dir", ci_str, staged.to_str().ok_or("utf8")?])
        .output()
        .map_err(|e| e.to_string())?;
    assert!(st.status.success(), "{}", String::from_utf8_lossy(&st.stderr));
    for f in [
        "CNAME",
        "robots.txt",
        "index.html",
        "get-started.html",
        "automation.html",
        "manual/index.html",
        "manual/latest/index.html",
        "manual/latest/defaults.html",
        "manual/latest/power-users.html",
        "manual/latest/registry/defaults.html",
        "sitemap.xml",
        "releases.xml",
        "llms.txt",
        "llms-full.txt",
        "agents.md",
        "skill.md",
        ".well-known/mcp/server-card.json",
    ] {
        assert!(staged.join(f).is_file(), "missing staged `{f}`");
    }
    assert!(
        fs::read_to_string(staged.join("manual/latest/index.html")).map_err(|e| e.to_string())?.contains("href=\"../index.html\">All versions</a>")
    );
    assert!(
        fs::read_to_string(staged.join("manual/latest/registry/defaults.html"))
            .map_err(|e| e.to_string())?
            .contains("href=\"../../index.html\">All versions</a>")
    );
    assert!(
        !staged.join("troubleshooting.html").exists() && !staged.join("manual/latest/manifest.json").exists() && !staged.join("ROADMAP.md").exists()
    );
    for (rel, html) in collect_html_map(&staged)? {
        assert!(!html.to_ascii_lowercase().contains("http-equiv=\"refresh\""), "staged `{rel}` must not emit meta-refresh");
    }

    run_xtask_fail(sim, &["docs-site", "--output", "target/../docs/preview"], "strictly outside `docs/`")?;
    let orig = fs::read_to_string(manual_out.join("v0.1/index.html")).map_err(|e| e.to_string())?;
    for p in ["v0.1/index.html", "latest/index.html"] {
        fs::write(manual_out.join(p), orig.replace("</body>", "<script>x()</script></body>")).map_err(|e| e.to_string())?;
    }
    run_xtask_fail(sim, &["docs-site", "--check", "--manual-dir", m_str, "--output", &p_str], "<script>")?;
    fs::write(manual_out.join("v0.1/index.html"), &orig).map_err(|e| e.to_string())?;
    fs::write(manual_out.join("latest/index.html"), orig.replace("CurveBook reference manual", "Stale")).map_err(|e| e.to_string())?;
    run_xtask_fail(sim, &["docs-site", "--check", "--manual-dir", m_str, "--output", &p_str], "does not match")?;
    fs::write(manual_out.join("latest/index.html"), &orig).map_err(|e| e.to_string())?;

    for tag in ["v0.2.0", "v0.1.1"] {
        assert!(Command::new("git").current_dir(sim).args(["tag", tag]).output().map_err(|e| e.to_string())?.status.success());
    }
    run_xtask_ok(sim, &["docs-site", "--release", "0.2.0", "--check"])?;
    run_xtask_ok(sim, &["docs-site", "--release", "0.1.1", "--check"])?;
    let latest_m: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(manual_out.join("latest/manifest.json")).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    assert_eq!(latest_m["version"], serde_json::json!("0.2.0"));
    Ok(())
}

#[test]
fn docs_site_math_callouts_figures_leaks_and_broken_root_pages() -> Result<(), String> {
    let root = workspace_root()?;
    let sb = ScratchDir::new(&root, "math-callout")?;
    let sim = &sb.path;
    SimRepoTemplate::shared()?.materialize_into(sim)?;

    let graphs_md = sim.join("docs/reference/graphs.md");
    let orig_graphs = fs::read_to_string(&graphs_md).map_err(|e| e.to_string())?;
    let mut headings = String::new();
    for i in 1..=9 {
        headings.push_str(&format!("## Section {i}\n\n$\\frac{{{i}}}{{2}}$ $\\sqrt{{x_{i}}}$ $\\bar{{d}}$ $\\Delta\\text{{AIC}}_c$.\n\n"));
    }
    let test_md = format!(
        "{orig_graphs}\n\n## Synthetic Suite\n\n> [!NOTE]\n> $\\alpha \\chi \\ge 5\\text{{ pt}}$ $K_{{\\text{{eff}}}}$.\n\n> [!WARNING]\n> Warn.\n\n$100 $HOME `$row`.\n\n$$\n\\chi^2 = \\frac{{(O - E)^2}}{{E}}\n$$\n\n![Shot](../images/workspace-split-fit.png)\n\n{headings}"
    );
    fs::write(&graphs_md, test_md).map_err(|e| e.to_string())?;
    run_xtask_ok(sim, &["docs-site", "--sitemap"])?;

    let out = ScratchDir::new(&root, "math-out")?;
    let out_str = out.path.to_str().ok_or("utf8")?;
    run_xtask_ok(sim, &["docs-site", "--check", "--output", out_str])?;
    let html = fs::read_to_string(out.path.join("graphs.html")).map_err(|e| e.to_string())?;
    for s in [
        "callout-note",
        "callout-warning",
        "<details class=\"toc\">",
        "<figure class=\"doc-figure\">",
        "<div class=\"math-block\">",
        "<span class=\"math-frac\">",
        "$100",
        "$HOME",
        "<code>$row</code>",
    ] {
        assert!(html.contains(s), "graphs.html missing `{s}`");
    }
    for (leak, needle) in [
        ("Raw \\frac{1}{2}.", "unrendered TeX macro"),
        ("Plain [!NOTE].", "callout marker"),
        ("<details open>\n<summary>Bad</summary>\n</details>", "disallowed raw HTML"),
        ("<div>Bad raw HTML</div>", "disallowed raw HTML"),
        ("Unknown $a \\notacommand b$.", "unknown TeX command"),
    ] {
        fs::write(&graphs_md, format!("{orig_graphs}\n\n{leak}\n")).map_err(|e| e.to_string())?;
        run_xtask_fail(sim, &["docs-site", "--check", "--output", out_str], needle)?;
    }
    fs::write(&graphs_md, &orig_graphs).map_err(|e| e.to_string())?;
    run_xtask_ok(sim, &["docs-site", "--sitemap"])?;
    let idx = sim.join("docs/index.html");
    let orig_idx = fs::read_to_string(&idx).map_err(|e| e.to_string())?;
    fs::write(&idx, orig_idx.replace("privacy.html", "does-not-exist.html")).map_err(|e| e.to_string())?;
    run_xtask_fail(sim, &["docs-site", "--check", "--output", out_str], "does-not-exist.html")?;
    // Before a concept DOI is minted, "easy to cite" copy is rejected; once it is minted, that
    // copy is allowed and the home page must instead carry the DOI-bearing citation.
    fs::write(&idx, orig_idx.replace("No tracking", "Easy to cite")).map_err(|e| e.to_string())?;
    match curvebook_doc::CURVEBOOK_CITATION.concept_doi {
        None => run_xtask_fail(sim, &["docs-site", "--check", "--output", out_str], "easy to cite")?,
        Some(doi) => {
            run_xtask_ok(sim, &["docs-site", "--check", "--output", out_str])?;
            fs::write(&idx, orig_idx.replace(doi, "10.5281/zenodo.0")).map_err(|e| e.to_string())?;
            run_xtask_fail(sim, &["docs-site", "--check", "--output", out_str], "docs/index.html: citation popover missing synced token")?;
        }
    }
    fs::write(&idx, orig_idx.replace("</head>", "<meta http-equiv=\"refresh\" content=\"0; url=manual/latest/index.html\"></head>"))
        .map_err(|e| e.to_string())?;
    run_xtask_fail(sim, &["docs-site", "--check", "--output", out_str], "refresh")?;
    fs::write(&idx, &orig_idx).map_err(|e| e.to_string())?;
    let cff = sim.join("CITATION.cff");
    let orig_cff = fs::read_to_string(&cff).map_err(|e| e.to_string())?;
    fs::write(&cff, orig_cff.replace("version: ", "version: 9.9.9-")).map_err(|e| e.to_string())?;
    run_xtask_fail(sim, &["docs-site", "--check", "--output", out_str], "CITATION.cff drifted")?;
    fs::write(&cff, orig_cff).map_err(|e| e.to_string())?;
    let priv_path = sim.join("docs/privacy.html");
    let orig_priv = fs::read_to_string(&priv_path).map_err(|e| e.to_string())?;
    fs::write(&priv_path, orig_priv.replace("</body>", "<script>alert(1)</script></body>")).map_err(|e| e.to_string())?;
    run_xtask_fail(sim, &["docs-site", "--check", "--output", out_str], "<script>")
}
