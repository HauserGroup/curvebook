//! Registry coverage and prose synchronization verification for `docs-site --check`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use curvebook_doc::analysis::AnalysisKindId;

use super::super::registries::{axis_scale_doc_labels, cli_subcommand_ids};
use super::super::sitemap::GeneratedSite;
use super::html_audit::PageFacts;

pub(super) fn check_registry_coverage(root: &Path, facts: &BTreeMap<String, PageFacts>, site: &GeneratedSite) -> Result<(), String> {
    let az_set: BTreeSet<&str> = facts.get("az-index.html").ok_or("missing `az-index.html`")?.hrefs.iter().map(String::as_str).collect();
    let e = &site.expected_coverage;
    for (page, ids, label) in [
        ("registry/commands.html", &e.engine_commands, "engine command"),
        ("registry/commands.html", &e.ui_commands, "UI command"),
        ("registry/shortcuts.html", &e.ui_shortcuts, "keyboard shortcut"),
        ("registry/mcp-tools.html", &e.mcp_tools, "MCP tool"),
        ("registry/mcp-tools.html", &e.mcp_prompts, "MCP prompt"),
        ("registry/cli.html", &e.cli_commands, "CLI subcommand"),
        ("registry/equations.html", &e.fit_equations, "fit equation"),
        ("registry/graphs.html", &e.graph_kinds, "graph kind"),
        ("registry/graphs.html", &e.graph_options, "graph option"),
        ("registry/tables.html", &e.table_kinds, "table kind"),
        ("registry/formats.html", &e.formats, "format descriptor"),
        ("registry/formats.html", &e.preference_keys, "preference schema key"),
        ("registry/defaults.html", &e.default_rationales, "statistical default rationale"),
    ] {
        let pf = facts.get(page).ok_or_else(|| format!("missing generated page `{page}`"))?;
        for id in ids {
            if !pf.ids.contains(id) {
                return Err(format!("missing {label} anchor `#{id}` in `{page}`"));
            }
            if !az_set.contains(format!("{page}#{id}").as_str()) {
                return Err(format!("missing {label} entry `{page}#{id}` in `az-index.html`"));
            }
        }
    }
    check_analysis_coverage(&e.analysis_kinds, &az_set, facts)?;

    let mcp_html = site.html_pages.get("registry/mcp-tools.html").ok_or("missing `registry/mcp-tools.html`")?;
    for scheme in ["sheet://", "result://"] {
        if !mcp_html.contains(scheme) {
            return Err(format!("`registry/mcp-tools.html` missing MCP resource scheme `{scheme}`"));
        }
    }

    check_prose_sync(root)
}

pub(super) fn check_analysis_coverage(analysis_kinds: &[String], az_set: &BTreeSet<&str>, facts: &BTreeMap<String, PageFacts>) -> Result<(), String> {
    let tables = facts.get("registry/tables.html").ok_or("missing `registry/tables.html`")?;
    let imported_slug = AnalysisKindId::ImportedSnapshot.slug();
    for slug in analysis_kinds {
        let (reg_id, doc_id) = (format!("analysis-kind-{slug}"), format!("analysis-{slug}"));
        if !tables.ids.contains(&reg_id) {
            return Err(format!("missing analysis kind anchor `#{reg_id}` in `registry/tables.html`"));
        }
        if slug == imported_slug {
            if !az_set.contains(format!("registry/tables.html#{reg_id}").as_str()) {
                return Err(format!("missing imported-snapshot entry `registry/tables.html#{reg_id}` in `az-index.html`"));
            }
            continue;
        }
        let target = az_set
            .iter()
            .find(|h| (h.starts_with("analyses.html#") || h.starts_with("analyses/")) && h.ends_with(&format!("#{doc_id}")))
            .ok_or_else(|| {
                format!(
                    "missing prose documentation section `{{#{doc_id}}}` for analysis kind `{slug}` in `docs/reference/analyses.md` or `docs/reference/analyses/*.md` (silent fallback to `registry/tables.html` is forbidden)"
                )
            })?;
        let (page, _) = target.split_once('#').ok_or("invalid analysis AZ link")?;
        if !facts.get(page).is_some_and(|a| a.ids.contains(&doc_id)) {
            return Err(format!("missing analysis kind anchor `#{doc_id}` in `{page}`"));
        }
    }
    Ok(())
}

fn check_prose_sync(root: &Path) -> Result<(), String> {
    let cli_md =
        std::fs::read_to_string(root.join("docs/reference/automation/cli.md")).map_err(|e| format!("read docs/reference/automation/cli.md: {e}"))?;
    let cli_ids = cli_subcommand_ids();
    check_cli_prose_sync(&cli_md, &cli_ids)?;

    let mcp_md =
        std::fs::read_to_string(root.join("docs/reference/automation/mcp.md")).map_err(|e| format!("read docs/reference/automation/mcp.md: {e}"))?;
    let mcp_tools: Vec<String> = curvebook_mcp::list_tools().into_iter().map(|t| t.name).collect();
    let mcp_tool_refs: Vec<&str> = mcp_tools.iter().map(String::as_str).collect();
    check_mcp_prose_sync(&mcp_md, &mcp_tool_refs)?;

    let graphs_md = std::fs::read_to_string(root.join("docs/reference/graphs.md")).map_err(|e| format!("read docs/reference/graphs.md: {e}"))?;
    check_axis_scale_prose_sync(&graphs_md, axis_scale_doc_labels())?;

    let prefs_raw = std::fs::read_to_string(root.join("docs/schemas/preferences.schema.json"))
        .map_err(|e| format!("read docs/schemas/preferences.schema.json: {e}"))?;
    let prefs_val: serde_json::Value = serde_json::from_str(&prefs_raw).map_err(|e| format!("parse docs/schemas/preferences.schema.json: {e}"))?;
    let pref_keys: Vec<&str> = prefs_val
        .get("properties")
        .and_then(serde_json::Value::as_object)
        .ok_or("docs/schemas/preferences.schema.json: missing top-level `properties` object")?
        .keys()
        .map(String::as_str)
        .collect();
    let settings_md =
        std::fs::read_to_string(root.join("docs/reference/settings.md")).map_err(|e| format!("read docs/reference/settings.md: {e}"))?;
    check_preference_keys_prose_sync(&settings_md, &pref_keys)
}

pub(super) fn check_cli_prose_sync(cli_md: &str, cli_ids: &[&str]) -> Result<(), String> {
    for &id in cli_ids {
        if id == "direct-command" {
            continue;
        }
        let exact = format!("`{id}`");
        let prefix = format!("`{id} ");
        if !cli_md.contains(&exact) && !cli_md.contains(&prefix) {
            return Err(format!("docs/reference/automation/cli.md: missing CLI subcommand `{id}` (expected `{exact}` or `{prefix}...`)"));
        }
    }
    Ok(())
}

pub(super) fn check_mcp_prose_sync(mcp_md: &str, core_tools: &[&str]) -> Result<(), String> {
    for &name in core_tools {
        let token = format!("`{name}`");
        if !mcp_md.contains(&token) {
            return Err(format!("docs/reference/automation/mcp.md: missing core MCP tool {token}"));
        }
    }
    Ok(())
}

fn contains_word(haystack: &str, needle: &str) -> bool {
    let bytes = haystack.as_bytes();
    haystack.match_indices(needle).any(|(pos, _)| {
        let prev_ok = pos.checked_sub(1).and_then(|i| bytes.get(i).copied()).is_none_or(|b| !crate::rust_lex::is_ident_byte(b));
        let next_ok = bytes.get(pos + needle.len()).copied().is_none_or(|b| !crate::rust_lex::is_ident_byte(b));
        prev_ok && next_ok
    })
}

pub(super) fn check_axis_scale_prose_sync(graphs_md: &str, scale_labels: &[&str]) -> Result<(), String> {
    for &label in scale_labels {
        if !contains_word(graphs_md, label) {
            return Err(format!("docs/reference/graphs.md: missing AxisScale variant label `{label}`"));
        }
    }
    Ok(())
}

pub(super) fn check_preference_keys_prose_sync(settings_md: &str, pref_keys: &[&str]) -> Result<(), String> {
    for &key in pref_keys {
        let token = format!("`{key}`");
        if !settings_md.contains(&token) {
            return Err(format!("docs/reference/settings.md: missing preference schema key {token}"));
        }
    }
    Ok(())
}
