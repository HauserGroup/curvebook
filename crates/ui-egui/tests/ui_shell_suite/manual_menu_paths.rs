use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use curvebook_ui_egui::dialogs_canvas::ANALYSIS_CATALOG;
use curvebook_ui_egui::i18n::tr;
use curvebook_ui_egui::{CuratedMenuNode, UiApp, curated_menu_bar};

/// Non-menu-bar bold breadcrumb paths intentionally documented in `docs/reference/`
/// (OS Settings paths and Welcome Hub screen actions rather than top-level app menus).
const NON_MENU_BAR_PATHS: &[&str] =
    &["Settings › Apps › Installed apps", "System Settings › Privacy & Security", "Welcome › New Data Table", "Welcome › Reuse an Analysis"];

fn collect_curated_menu_paths(sections: &[curvebook_ui_egui::CuratedMenuSection]) -> BTreeSet<String> {
    fn visit(nodes: &[CuratedMenuNode], prefix: &mut Vec<String>, out: &mut BTreeSet<String>) {
        for node in nodes {
            match node {
                CuratedMenuNode::SectionHeader(_) | CuratedMenuNode::Separator => {}
                CuratedMenuNode::Action(tip) => {
                    prefix.push(tip.localized_label.to_string());
                    out.insert(prefix.join(" › "));
                    prefix.pop();
                }
                CuratedMenuNode::Submenu { title, children, .. } => {
                    prefix.push(title.clone());
                    out.insert(prefix.join(" › "));
                    visit(children, prefix, out);
                    prefix.pop();
                }
            }
        }
    }
    let mut out = BTreeSet::new();
    for sec in sections {
        let mut prefix = vec![sec.title.to_owned()];
        visit(&sec.nodes, &mut prefix, &mut out);
    }
    out
}

fn extract_bold_menu_paths(md: &str) -> Vec<(usize, String)> {
    let mut found = Vec::new();
    let mut in_fence = false;
    let mut fence_char = '\0';

    for (idx, line) in md.lines().enumerate() {
        let trimmed = line.trim_start();
        if !in_fence {
            if trimmed.starts_with("```") {
                in_fence = true;
                fence_char = '`';
                continue;
            }
            if trimmed.starts_with("~~~") {
                in_fence = true;
                fence_char = '~';
                continue;
            }
        } else {
            let marker = if fence_char == '`' { "```" } else { "~~~" };
            if trimmed.starts_with(marker) {
                in_fence = false;
            }
            continue;
        }

        let bytes = line.as_bytes();
        let mut i = 0;
        let mut in_code = false;
        while i < bytes.len() {
            if bytes.get(i) == Some(&b'`') {
                in_code = !in_code;
                i += 1;
                continue;
            }
            if !in_code && bytes.get(i) == Some(&b'*') && bytes.get(i + 1) == Some(&b'*') {
                let start = i + 2;
                if let Some(rest) = line.get(start..)
                    && let Some(rel_end) = rest.find("**")
                    && let Some(raw_inner) = rest.get(..rel_end)
                {
                    let inner = raw_inner.trim();
                    if inner.contains('›') {
                        found.push((idx + 1, inner.to_owned()));
                    }
                    i = start + rel_end + 2;
                    continue;
                }
            }
            i += 1;
        }
    }
    found
}

fn extract_html_strong_menu_paths(html: &str) -> Vec<(usize, String)> {
    let mut found = Vec::new();
    for (idx, line) in html.lines().enumerate() {
        let mut rest = line;
        while let Some((_, after_open)) = rest.split_once("<strong>") {
            let Some((raw_inner, after_close)) = after_open.split_once("</strong>") else { break };
            let inner = raw_inner.replace("&amp;", "&").trim().to_owned();
            if !inner.contains('<') && inner.contains('›') {
                found.push((idx + 1, inner));
            }
            rest = after_close;
        }
    }
    found
}

fn check_extracted_menu_paths(rel_path: &str, extracted: &[(usize, String)], valid_paths: &BTreeSet<String>) -> Vec<String> {
    let mut errors = Vec::new();
    for (line_no, path) in extracted {
        if valid_paths.contains(path) || NON_MENU_BAR_PATHS.contains(&path.as_str()) {
            continue;
        }
        let top = path.split(" › ").next().unwrap_or("");
        let top_prefix = format!("{top} › ");
        let suggestions: Vec<&str> = valid_paths.iter().filter(|candidate| candidate.starts_with(&top_prefix)).map(String::as_str).collect();
        if suggestions.is_empty() {
            errors.push(format!("{rel_path}:{line_no}: unknown menu path `**{path}**`"));
        } else {
            errors.push(format!("{rel_path}:{line_no}: unknown menu path `**{path}**` (valid `{top}` paths: {})", suggestions.join(" | ")));
        }
    }
    errors
}

fn check_manual_menu_paths(rel_path: &str, md: &str, valid_paths: &BTreeSet<String>) -> (usize, Vec<String>) {
    let extracted = extract_bold_menu_paths(md);
    let errors = check_extracted_menu_paths(rel_path, &extracted, valid_paths);
    (extracted.len(), errors)
}

fn collect_markdown_files(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    let entries = fs::read_dir(dir).map_err(|e| format!("failed to read {}: {e}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("failed to read dir entry in {}: {e}", dir.display()))?;
        let path = entry.path();
        if path.is_dir() {
            collect_markdown_files(&path, out)?;
        } else if path.extension().and_then(|s| s.to_str()) == Some("md") {
            out.push(path);
        }
    }
    Ok(())
}

#[test]
fn manual_bold_menu_paths_match_curated_menu_tree() -> Result<(), String> {
    let mut app = UiApp::new();
    app.locale = "en".to_owned();
    app.host_draws_menu_bar = false;
    let valid_paths = collect_curated_menu_paths(&curated_menu_bar(&app));
    assert!(valid_paths.len() >= 60, "expected curated menu tree to contain >= 60 paths, got {}", valid_paths.len());

    // Negative & positive self-tests for the extractor/validator guard.
    let (_, bogus_leaf_errs) = check_manual_menu_paths("self-test.md", "Choose **File › Export › Bogus Format**.", &valid_paths);
    assert_eq!(bogus_leaf_errs.len(), 1, "guard must reject unknown leaf path");
    let (_, ellipsis_errs) = check_manual_menu_paths("self-test.md", "Choose **File › Save…**.", &valid_paths);
    assert_eq!(ellipsis_errs.len(), 1, "guard must reject spurious trailing ellipsis on immediate commands");
    let (_, missing_ellipsis_errs) = check_manual_menu_paths("self-test.md", "Choose **File › Open**.", &valid_paths);
    assert_eq!(missing_ellipsis_errs.len(), 1, "guard must reject missing trailing ellipsis on dialog commands");
    let (_, bogus_root_errs) = check_manual_menu_paths("self-test.md", "Choose **Format › Data › Advanced**.", &valid_paths);
    assert_eq!(bogus_root_errs.len(), 1, "guard must reject unknown top-level menu");
    let (_, fenced_errs) = check_manual_menu_paths("self-test.md", "```md\n**File › Bogus**\n```\nChoose **File › Export › Figure…**.", &valid_paths);
    assert!(fenced_errs.is_empty(), "guard must ignore fenced code blocks and accept valid paths: {fenced_errs:?}");

    let repo_root =
        Path::new(env!("CARGO_MANIFEST_DIR")).parent().and_then(Path::parent).ok_or("could not resolve workspace root from CARGO_MANIFEST_DIR")?;
    let ref_root = repo_root.join("docs/reference");
    let mut md_files = Vec::new();
    collect_markdown_files(&ref_root, &mut md_files)?;
    md_files.sort();
    assert!(md_files.len() >= 10, "expected >= 10 markdown files under {}, found {}", ref_root.display(), md_files.len());

    let mut total_checked = 0usize;
    let mut all_errors = Vec::new();
    for path in &md_files {
        let rel = path.strip_prefix(repo_root).unwrap_or(path).display().to_string();
        let md = fs::read_to_string(path).map_err(|e| format!("failed to read {rel}: {e}"))?;
        let (count, errs) = check_manual_menu_paths(&rel, &md, &valid_paths);
        total_checked += count;
        all_errors.extend(errs);
    }

    for file in ["index.html", "open-pzfx-files.html", "linux.html", "faq.html", "privacy.html", "pzfx-format-specification.html"] {
        let html_path = repo_root.join("docs").join(file);
        let html = fs::read_to_string(&html_path).map_err(|e| format!("failed to read docs/{file}: {e}"))?;
        let extracted = extract_html_strong_menu_paths(&html);
        total_checked += extracted.len();
        all_errors.extend(check_extracted_menu_paths(&format!("docs/{file}"), &extracted, &valid_paths));
    }

    assert!(total_checked >= 20, "expected >= 20 bold menu paths in docs/reference/**/*.md and docs/*.html, found {total_checked}");
    if !all_errors.is_empty() {
        return Err(format!(
            "Found {} menu-path mismatch(es) in docs (checked {total_checked} paths across {} markdown files + landing HTML):\n{}",
            all_errors.len(),
            md_files.len(),
            all_errors.join("\n")
        ));
    }
    Ok(())
}

#[test]
fn manual_analyze_catalog_and_dialog_labels_match_ui() -> Result<(), String> {
    let repo_root =
        Path::new(env!("CARGO_MANIFEST_DIR")).parent().and_then(Path::parent).ok_or("could not resolve workspace root from CARGO_MANIFEST_DIR")?;
    let catalog_labels: BTreeSet<&str> = ANALYSIS_CATALOG.iter().map(|item| item.label).collect();

    let using_app = fs::read_to_string(repo_root.join("docs/reference/using-the-app.md")).map_err(|e| e.to_string())?;
    let mut arrow_lines_checked = 0usize;
    for (idx, line) in using_app.lines().enumerate() {
        if let Some((_, rhs)) = line.split_once("→")
            && line.contains("**Analyze › Analyze…**")
        {
            arrow_lines_checked += 1;
            let stop = rhs.split(';').next().unwrap_or(rhs).split(". ").next().unwrap_or(rhs);
            let mut rest = stop;
            while let Some((_, after)) = rest.split_once("**") {
                let Some((bold, tail)) = after.split_once("**") else { break };
                assert!(
                    catalog_labels.contains(bold),
                    "docs/reference/using-the-app.md:{}: bold Analyze catalog label `**{bold}**` not found in ANALYSIS_CATALOG",
                    idx + 1
                );
                rest = tail;
            }
        }
    }
    assert!(arrow_lines_checked >= 2, "expected >= 2 Analyze arrow rows in using-the-app.md");

    let concepts = fs::read_to_string(repo_root.join("docs/reference/concepts.md")).map_err(|e| e.to_string())?;
    let nav_results = tr("en", "nav.results");
    assert!(
        concepts.contains(&format!("| **{nav_results}** |")) && !concepts.contains("| **Analyses** |"),
        "docs/reference/concepts.md must use exact Navigator label `**{nav_results}**`"
    );

    let anova_wf = fs::read_to_string(repo_root.join("docs/reference/workflows/one-way-anova-tukey-export.md")).map_err(|e| e.to_string())?;
    for key in ["stat_params.post_hoc.tukey", "stat_params.post_hoc.dunnett", "stat_params.post_hoc.dunn"] {
        let label = tr("en", key);
        assert!(anova_wf.contains(&format!("**{label}**")), "one-way-anova-tukey-export.md must cite exact UI label `**{label}**` ({key})");
    }

    let km_wf = fs::read_to_string(repo_root.join("docs/reference/workflows/kaplan-meier-survival-log-rank.md")).map_err(|e| e.to_string())?;
    let tick_lbl = tr("en", "inspector.axes.major_tick_interval");
    assert!(km_wf.contains(&format!("**{tick_lbl}**")), "kaplan-meier-survival-log-rank.md must cite exact UI label `**{tick_lbl}**`");

    let fig_wf = fs::read_to_string(repo_root.join("docs/reference/workflows/make-a-publication-figure.md")).map_err(|e| e.to_string())?;
    for fmt_lbl in ["PDF (Vector)", "SVG (Vector)", "PNG (Raster)", "TIFF (Deflate)"] {
        assert!(fig_wf.contains(&format!("**{fmt_lbl}**")), "make-a-publication-figure.md must cite exact Export Figure label `**{fmt_lbl}**`");
    }
    Ok(())
}
