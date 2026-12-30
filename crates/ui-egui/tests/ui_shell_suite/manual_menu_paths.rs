use crate::prelude::*;
use std::collections::BTreeMap;
use std::fs;

use curvebook_ui_egui::{CuratedMenuNode, curated_menu_bar};

/// Non-menu-bar bold breadcrumb paths intentionally documented in `docs/reference/`,
/// `docs/mcp-for-beginners.md`, and landing HTML pages (OS Settings paths, third-party
/// desktop client settings such as Claude Desktop, and Welcome Hub screen actions rather
/// than top-level CurveBook menus).
const NON_MENU_BAR_PATHS: &[&str] = &[
    // OS Settings paths (Windows / macOS)
    "Settings › Apps › Installed apps",
    "System Settings › Privacy & Security",
    // Claude Desktop extension installer path (`docs/mcp-for-beginners.md`)
    "Settings › Extensions › Advanced › Install Extension",
    // Welcome Hub screen actions (not top-level menu bar entries)
    "Welcome › New Data Table",
    "Welcome › Reuse an Analysis",
    "Welcome to CurveBook › Open Example",
];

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

fn collect_landing_html_files(docs_dir: &Path) -> Result<Vec<PathBuf>, String> {
    let entries = fs::read_dir(docs_dir).map_err(|e| format!("failed to read {}: {e}", docs_dir.display()))?;
    let mut out = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| format!("failed to read dir entry in {}: {e}", docs_dir.display()))?;
        let path = entry.path();
        let is_404 = path.file_name().and_then(|n| n.to_str()) == Some("404.html");
        if !is_404 && path.is_file() && path.extension().and_then(|s| s.to_str()) == Some("html") {
            out.push(path);
        }
    }
    out.sort();
    Ok(out)
}

fn workspace_root() -> Result<PathBuf, String> {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .ok_or_else(|| String::from("could not resolve workspace root from CARGO_MANIFEST_DIR"))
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

    let repo_root = workspace_root()?;
    let ref_root = repo_root.join("docs/reference");
    let mut md_files = Vec::new();
    collect_markdown_files(&ref_root, &mut md_files)?;
    let mcp_beginners = repo_root.join("docs/mcp-for-beginners.md");
    if !mcp_beginners.is_file() {
        return Err(format!("expected {} to exist", mcp_beginners.display()));
    }
    md_files.push(mcp_beginners);
    md_files.sort();
    assert!(md_files.len() >= 11, "expected >= 11 markdown files under docs/reference/ + mcp-for-beginners.md, found {}", md_files.len());

    let mut total_checked = 0usize;
    let mut all_errors = Vec::new();
    for path in &md_files {
        let rel = path.strip_prefix(&repo_root).unwrap_or(path).display().to_string();
        let md = fs::read_to_string(path).map_err(|e| format!("failed to read {rel}: {e}"))?;
        let (count, errs) = check_manual_menu_paths(&rel, &md, &valid_paths);
        total_checked += count;
        all_errors.extend(errs);
    }

    let html_files = collect_landing_html_files(&repo_root.join("docs"))?;
    assert!(html_files.len() >= 10, "expected >= 10 landing HTML files under docs/ (excluding 404.html), found {}", html_files.len());
    for html_path in &html_files {
        let rel = html_path.strip_prefix(&repo_root).unwrap_or(html_path).display().to_string();
        let html = fs::read_to_string(html_path).map_err(|e| format!("failed to read {rel}: {e}"))?;
        let extracted = extract_html_strong_menu_paths(&html);
        total_checked += extracted.len();
        all_errors.extend(check_extracted_menu_paths(&rel, &extracted, &valid_paths));
    }

    assert!(
        total_checked >= 20,
        "expected >= 20 bold menu paths across docs/reference/**/*.md, docs/mcp-for-beginners.md, and docs/*.html, found {total_checked}"
    );
    if !all_errors.is_empty() {
        return Err(format!(
            "Found {} menu-path mismatch(es) in docs (checked {total_checked} paths across {} markdown files + {} landing HTML files):\n{}",
            all_errors.len(),
            md_files.len(),
            html_files.len(),
            all_errors.join("\n")
        ));
    }
    Ok(())
}

fn take_rust_ident(s: &str) -> (String, &str) {
    let ident: String = s.chars().take_while(|&c| c.is_ascii_alphanumeric() || c == '_').collect();
    let rest = s.strip_prefix(ident.as_str()).unwrap_or("");
    (ident, rest)
}

fn extract_human_wf_refs_from_comment(comment: &str, start_line: usize, out: &mut Vec<(usize, String, String)>) -> usize {
    let mut found_here = 0usize;
    let mut rest = comment;
    let mut line_no = start_line;
    while let Some((before, after_prefix)) = rest.split_once("human_wf_") {
        line_no += before.bytes().filter(|&b| b == b'\n').count();
        let preceded_by_ident = before.chars().next_back().is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
        let (mod_suffix, after_mod) = take_rust_ident(after_prefix);
        if !preceded_by_ident
            && !mod_suffix.is_empty()
            && let Some(after_colons) = after_mod.strip_prefix("::")
        {
            let (fn_name, after_fn) = take_rust_ident(after_colons);
            if !fn_name.is_empty() {
                out.push((line_no, format!("human_wf_{mod_suffix}"), fn_name));
                found_here += 1;
            }
            rest = after_fn;
        } else {
            rest = after_mod;
        }
    }
    found_here
}

fn extract_verified_gui_path_refs(rel_path: &str, md: &str) -> (Vec<(usize, String, String)>, Vec<String>) {
    let mut refs = Vec::new();
    let mut errors = Vec::new();
    let mut rest = md;
    let mut line_no = 1usize;
    while let Some((before, after_open)) = rest.split_once("<!--") {
        line_no += before.bytes().filter(|&b| b == b'\n').count();
        let Some((comment_body, after_close)) = after_open.split_once("-->") else {
            break;
        };
        if comment_body.contains("Verified GUI path") {
            let count = extract_human_wf_refs_from_comment(comment_body, line_no, &mut refs);
            if count == 0 {
                errors.push(format!("{rel_path}:{line_no}: `Verified GUI path` comment cites no `human_wf_*::<fn>` test reference"));
            }
        }
        line_no += comment_body.bytes().filter(|&b| b == b'\n').count();
        rest = after_close;
    }
    (refs, errors)
}

fn defines_test_fn(src: &str, fn_name: &str) -> bool {
    let sig = format!("fn {fn_name}(");
    src.lines().any(|line| {
        let trimmed = line.trim_start();
        if trimmed.starts_with("//") {
            return false;
        }
        let Some((before, _)) = trimmed.split_once(&sig) else {
            return false;
        };
        before.is_empty() || before.ends_with(char::is_whitespace)
    })
}

fn load_human_wf_module<'a>(suite_dir: &Path, module_name: &str, cache: &'a mut BTreeMap<String, Option<String>>) -> Result<Option<&'a str>, String> {
    if !cache.contains_key(module_name) {
        let path = suite_dir.join(format!("{module_name}.rs"));
        let contents =
            if path.is_file() { Some(fs::read_to_string(&path).map_err(|e| format!("failed to read {}: {e}", path.display()))?) } else { None };
        cache.insert(module_name.to_owned(), contents);
    }
    Ok(cache.get(module_name).and_then(Option::as_deref))
}

fn check_t10_verified_gui_paths(
    rel_path: &str,
    md: &str,
    suite_dir: &Path,
    cache: &mut BTreeMap<String, Option<String>>,
) -> Result<(usize, Vec<String>), String> {
    let (refs, mut errors) = extract_verified_gui_path_refs(rel_path, md);
    for (line_no, module_name, fn_name) in &refs {
        match load_human_wf_module(suite_dir, module_name, cache)? {
            None => errors.push(format!(
                "{rel_path}:{line_no}: `Verified GUI path` references missing module `crates/ui-egui/tests/human_wf_suite/{module_name}.rs` (`{module_name}::{fn_name}`)"
            )),
            Some(src) if !defines_test_fn(src, fn_name) => errors.push(format!(
                "{rel_path}:{line_no}: `Verified GUI path` references missing test function `fn {fn_name}(` in `crates/ui-egui/tests/human_wf_suite/{module_name}.rs`"
            )),
            Some(_) => {}
        }
    }
    Ok((refs.len(), errors))
}

#[test]
fn manual_t10_verified_gui_paths_exist_in_human_wf_suite() -> Result<(), String> {
    let repo_root = workspace_root()?;
    let suite_dir = repo_root.join("crates/ui-egui/tests/human_wf_suite");
    let mut cache = BTreeMap::new();

    // Negative & positive self-tests for T10 `Verified GUI path` verification.
    let (_, bogus_fn_errs) =
        check_t10_verified_gui_paths("self-test.md", "<!-- Verified GUI path (step 1): human_wf_01_06::does_not_exist -->", &suite_dir, &mut cache)?;
    assert_eq!(bogus_fn_errs.len(), 1, "guard must reject bogus test function `human_wf_01_06::does_not_exist`");
    let (_, bogus_mod_errs) = check_t10_verified_gui_paths(
        "self-test.md",
        "<!-- Verified GUI paths (steps 1–2): human_wf_nonexistent::some_test -->",
        &suite_dir,
        &mut cache,
    )?;
    assert_eq!(bogus_mod_errs.len(), 1, "guard must reject missing `human_wf_*` module file");
    let (_, empty_ref_errs) =
        check_t10_verified_gui_paths("self-test.md", "<!-- Verified GUI path (step 1): not_a_valid_ref -->", &suite_dir, &mut cache)?;
    assert_eq!(empty_ref_errs.len(), 1, "guard must reject `Verified GUI path` comment without `human_wf_*::<fn>`");
    let (ok_count, ok_errs) = check_t10_verified_gui_paths(
        "self-test.md",
        "<!-- Verified GUI paths (steps 1–2): human_wf_01_06::wf01_human_xy_dose_response_format_exclude_with_reason -->\n\
         <!-- Verified GUI path (step 3): human_wf_07_12::wf07_human_unpaired_student_and_welch_t_test_with_predicates -->",
        &suite_dir,
        &mut cache,
    )?;
    assert_eq!(ok_count, 2, "guard must extract both plural and singular `Verified GUI path` comments");
    assert!(ok_errs.is_empty(), "guard must accept existing human_wf_suite test references: {ok_errs:?}");

    let ref_root = repo_root.join("docs/reference");
    let mut md_files = Vec::new();
    collect_markdown_files(&ref_root, &mut md_files)?;
    md_files.sort();

    let mut total_refs = 0usize;
    let mut all_errors = Vec::new();
    for path in &md_files {
        let rel = path.strip_prefix(&repo_root).unwrap_or(path).display().to_string();
        let md = fs::read_to_string(path).map_err(|e| format!("failed to read {rel}: {e}"))?;
        let (count, errs) = check_t10_verified_gui_paths(&rel, &md, &suite_dir, &mut cache)?;
        total_refs += count;
        all_errors.extend(errs);
    }

    assert!(total_refs >= 50, "expected >= 50 `Verified GUI path` references in docs/reference/**/*.md, found {total_refs}");
    if !all_errors.is_empty() {
        return Err(format!(
            "Found {} broken T10 `Verified GUI path` reference(s) across {} markdown files ({total_refs} refs checked):\n{}",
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

#[test]
fn preferences_schema_covers_all_workspace_pref_keys() -> Result<(), String> {
    let repo_root = workspace_root()?;
    let schema_path = repo_root.join("docs/schemas/preferences.schema.json");
    let schema_raw = fs::read_to_string(&schema_path).map_err(|e| format!("read {}: {e}", schema_path.display()))?;
    let schema_val: serde_json::Value = serde_json::from_str(&schema_raw).map_err(|e| format!("parse {}: {e}", schema_path.display()))?;
    let schema_props: BTreeSet<String> = schema_val
        .get("properties")
        .and_then(serde_json::Value::as_object)
        .ok_or("docs/schemas/preferences.schema.json missing top-level `properties` object")?
        .keys()
        .cloned()
        .collect();
    let compiled_keys: BTreeSet<String> = curvebook_format::schemas::PREFERENCES_SCHEMA_KEYS.iter().map(|&k| k.to_owned()).collect();
    assert_eq!(schema_props, compiled_keys, "docs/schemas/preferences.schema.json drifted from PREFERENCES_SCHEMA_KEYS");

    // Serialize a populated `PreferencesFile` to verify every core typed struct field is covered.
    let mut prefs_file = curvebook_format::PreferencesFile {
        locale: Some(String::from("en")),
        theme: Some(String::from("light")),
        ..curvebook_format::PreferencesFile::default()
    };
    prefs_file.shortcuts.insert(String::from("ui.palette.open"), String::from("Ctrl+K"));
    let serialized = serde_json::to_value(&prefs_file).map_err(|e| format!("serialize PreferencesFile: {e}"))?;
    let core_keys: BTreeSet<String> = serialized.as_object().ok_or("PreferencesFile must serialize as JSON object")?.keys().cloned().collect();

    // Collect every key written by `workspace_prefs` helpers (including every `BOOL_PREF_SPECS` entry).
    let mut expected_keys = core_keys;
    for spec in curvebook_ui_egui::BOOL_PREF_SPECS {
        expected_keys.insert(spec.key.to_owned());
    }
    let mut extra = serde_json::Map::new();
    curvebook_ui_egui::write_ui_scale_to_preferences_extra(&mut extra, 1.25);
    curvebook_ui_egui::write_display_ppi_override_to_preferences_extra(&mut extra, Some(110.0));
    let layout = curvebook_ui_egui::WorkspaceLayoutPreferences { navigator_open: false, ..Default::default() };
    curvebook_ui_egui::write_workspace_layout_to_preferences_extra(&mut extra, layout);
    let mut recent = curvebook_ui_egui::RecentItemsPreferences::default();
    recent.record_file("study/demo.curvebook");
    curvebook_ui_egui::write_recent_items_to_preferences_extra(&mut extra, &recent);
    let mut desc = curvebook_doc::DescriptiveSpec::for_new_analysis();
    desc.run_normality_battery = true;
    curvebook_ui_egui::write_descriptive_default_to_preferences_extra(&mut extra, Some(&desc));
    let export_state = curvebook_ui_egui::dialogs_canvas::ExportFigureState { dpi: 600, ..Default::default() };
    curvebook_ui_egui::write_export_figure_default_to_preferences_extra(&mut extra, Some(&export_state));
    expected_keys.extend(extra.keys().cloned());
    expected_keys.insert(String::from("shortcuts_reset"));

    // Also scan `crates/ui-egui/src/workspace_prefs.rs` for any literal `extra.insert(String::from("..."))` key
    // so adding a new preference writer cannot silently escape the schema parity test.
    let ws_src = fs::read_to_string(repo_root.join("crates/ui-egui/src/workspace_prefs.rs")).map_err(|e| format!("read workspace_prefs.rs: {e}"))?;
    let mut rest = ws_src.as_str();
    while let Some((_, after)) = rest.split_once("extra.insert(String::from(\"") {
        let Some((key, tail)) = after.split_once('"') else { break };
        if !key.is_empty() {
            expected_keys.insert(key.to_owned());
        }
        rest = tail;
    }

    let missing_in_compiled: Vec<&String> = expected_keys.difference(&compiled_keys).collect();
    assert!(
        missing_in_compiled.is_empty(),
        "preference key(s) written by workspace_prefs / PreferencesFile are missing from PREFERENCES_SCHEMA_KEYS: {missing_in_compiled:?}"
    );
    let missing_in_schema: Vec<&String> = expected_keys.difference(&schema_props).collect();
    assert!(
        missing_in_schema.is_empty(),
        "preference key(s) written by workspace_prefs / PreferencesFile are missing from docs/schemas/preferences.schema.json: {missing_in_schema:?}"
    );
    Ok(())
}
