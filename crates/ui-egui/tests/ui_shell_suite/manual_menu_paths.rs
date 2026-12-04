use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use curvebook_ui_egui::{CuratedMenuNode, UiApp, curated_menu_bar};

/// Non-menu-bar bold breadcrumb paths intentionally documented in `docs/reference/`
/// (OS Settings paths and Welcome Hub screen actions rather than top-level app menus).
const NON_MENU_BAR_PATHS: &[&str] = &["Settings › Apps › Installed apps", "Welcome › New Data Table", "Welcome › Reuse an Analysis"];

fn collect_curated_menu_paths(sections: &[curvebook_ui_egui::CuratedMenuSection]) -> BTreeSet<String> {
    fn visit(nodes: &[CuratedMenuNode], prefix: &mut Vec<String>, out: &mut BTreeSet<String>) {
        for node in nodes {
            match node {
                CuratedMenuNode::Separator => {}
                CuratedMenuNode::Action(tip) => {
                    prefix.push(tip.localized_label.to_owned());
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

fn check_manual_menu_paths(rel_path: &str, md: &str, valid_paths: &BTreeSet<String>) -> (usize, Vec<String>) {
    let extracted = extract_bold_menu_paths(md);
    let mut errors = Vec::new();
    for (line_no, path) in &extracted {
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

    assert!(total_checked >= 20, "expected >= 20 bold menu paths in docs/reference/**/*.md, found {total_checked}");
    if !all_errors.is_empty() {
        return Err(format!(
            "Found {} menu-path mismatch(es) in docs/reference/**/*.md (checked {total_checked} bold paths across {} files):\n{}",
            all_errors.len(),
            md_files.len(),
            all_errors.join("\n")
        ));
    }
    Ok(())
}
