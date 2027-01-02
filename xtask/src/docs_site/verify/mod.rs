//! Static HTML, security/CSP, registry coverage, link/fragment, snapshot manifest,
//! readability lint, and compliance verification for `docs-site --check`.

mod coverage;
mod html_audit;
mod readability;
mod snapshots;

use std::collections::BTreeMap;
use std::path::Path;

use super::sitemap::GeneratedSite;
use crate::scan_util::has_ext_ci;

pub use readability::check_guide_readability;
pub(crate) use snapshots::{SnapshotDir, collect_snapshot_dirs};
pub use snapshots::{check_manual_snapshots, check_no_committed_generated_site_files, check_no_committed_manual_html, check_root_pages};

pub(crate) fn verify_site(
    root: &Path,
    preview_out_dir: &Path,
    preview_site: &GeneratedSite,
    manual_dir: &Path,
    manual_site: Option<&GeneratedSite>,
    built_files: Option<&super::BuiltManualFiles>,
) -> Result<(), String> {
    verify_generated_pages(root, preview_out_dir, preview_site)?;
    let catalog = crate::assets::load_repo_asset_catalog(root)?;
    run_hygiene_scanners(&catalog, preview_out_dir, false, manual_site.is_some())?;
    if let Some(site) = manual_site {
        verify_generated_pages(root, &manual_dir.join("latest"), site)?;
    }
    check_guide_readability(root)?;
    verify_workspace_and_manual(root, manual_dir, &catalog, built_files)
}

pub(crate) fn verify_manual_snapshot_build(
    root: &Path,
    manual_dir: &Path,
    snapshot_sub: &str,
    manual_site: &GeneratedSite,
    built_files: Option<&super::BuiltManualFiles>,
) -> Result<(), String> {
    verify_generated_pages(root, &manual_dir.join(snapshot_sub), manual_site)?;
    check_guide_readability(root)?;
    let catalog = crate::assets::load_repo_asset_catalog(root)?;
    verify_workspace_and_manual(root, manual_dir, &catalog, built_files)
}

fn verify_generated_pages(root: &Path, out_dir: &Path, site: &GeneratedSite) -> Result<(), String> {
    html_audit::check_exclusions(site)?;
    let mut facts = BTreeMap::new();
    for (rel, html) in &site.html_pages {
        if site.meta.is_release_snapshot && !html.contains("itemtype=\"https://schema.org/BreadcrumbList\"") {
            return Err(format!("{rel}: published manual page is missing schema.org/BreadcrumbList breadcrumbs"));
        }
        facts.insert(rel.clone(), html_audit::audit_single_html(rel, html)?);
    }
    html_audit::check_unique_titles_and_descriptions(&facts)?;
    html_audit::check_page_map_links_and_fragments(root, out_dir, site.meta.is_release_snapshot, &facts)?;
    coverage::check_registry_coverage(root, &facts, site)?;
    html_audit::check_allowlisted_manual_topic_urls(&facts)
}

fn verify_workspace_and_manual(
    root: &Path,
    manual_dir: &Path,
    catalog: &crate::assets::RepoAssetCatalog,
    built_files: Option<&super::BuiltManualFiles>,
) -> Result<(), String> {
    check_no_committed_manual_html(root)?;
    check_no_committed_generated_site_files(root)?;
    check_manual_snapshots(root, manual_dir)?;
    check_root_pages(root, manual_dir)?;
    check_software_citation_sync(root)?;
    super::seo::check_search_metadata_with_built(root, Some(manual_dir), built_files)?;
    crate::pages_site::check_publish_set_with_manual(root, Some(manual_dir))?;
    run_hygiene_scanners(catalog, manual_dir, true, false)
}

fn check_software_citation_sync(root: &Path) -> Result<(), String> {
    use crate::scan_util::normalize_newlines;
    use curvebook_doc::CURVEBOOK_CITATION;

    let read_norm = |rel: &str| std::fs::read_to_string(root.join(rel)).map(|s| normalize_newlines(&s)).map_err(|e| format!("{rel}: {e}"));
    let ws_ver = crate::version::read_workspace_version_from_root(root)?;
    if read_norm("CITATION.cff")? != normalize_newlines(&CURVEBOOK_CITATION.render_citation_cff(&ws_ver)) {
        return Err(String::from("CITATION.cff drifted from curvebook_doc::CURVEBOOK_CITATION (or Cargo.toml version)"));
    }
    let (plain_ref, bibtex) = (CURVEBOOK_CITATION.plain_text_reference(None), CURVEBOOK_CITATION.bibtex(None));
    let (index_html, get_started, readme, faq_html) =
        (read_norm("docs/index.html")?, read_norm("docs/reference/get-started.md")?, read_norm("README.md")?, read_norm("docs/faq.html")?);
    let check_tokens = |rel: &str, body: &str, section: &str, needles: &[&str]| -> Result<(), String> {
        needles.iter().try_for_each(|&n| if body.contains(n) { Ok(()) } else { Err(format!("{rel}: {section} missing synced token `{n}`")) })
    };
    check_tokens(
        "docs/index.html",
        &index_html,
        "citation popover",
        &[
            "popovertarget=\"cite-popover\"",
            "id=\"cite-popover\"",
            " popover ",
            "CITATION.cff",
            "manual/latest/get-started.html#how-to-cite",
            &plain_ref,
            &bibtex,
        ],
    )?;
    check_tokens("docs/reference/get-started.md", &get_started, "How to cite section", &["{#how-to-cite}", "CITATION.cff", &plain_ref, &bibtex])?;
    check_tokens("README.md", &readme, "Citing CurveBook section", &["CITATION.cff", &plain_ref, &bibtex])?;
    let citation_pages = [("docs/index.html", &index_html), ("docs/reference/get-started.md", &get_started), ("README.md", &readme)];
    if let Some(doi) = CURVEBOOK_CITATION.concept_doi {
        for (rel, body) in citation_pages {
            if !body.contains(doi) {
                return Err(format!("{rel}: missing minted concept DOI `{doi}`"));
            }
        }
    } else {
        for (rel, body) in citation_pages.into_iter().chain(std::iter::once(("docs/faq.html", &faq_html))) {
            let lower = body.to_ascii_lowercase();
            if let Some(f) = ["10.5281/zenodo.", "easy to cite"].into_iter().find(|f| lower.contains(f)) {
                return Err(format!("{rel}: `{f}` is forbidden before CURVEBOOK_CITATION.concept_doi is minted and resolving"));
            }
        }
    }
    Ok(())
}

fn run_hygiene_scanners(
    catalog: &crate::assets::RepoAssetCatalog,
    out_dir: &Path,
    is_manual_build_dir: bool,
    static_assets_only: bool,
) -> Result<(), String> {
    let cfg = crate::release_scan::CombinedDistConfig {
        run_brands: true,
        run_cleanroom: true,
        brand_display_prefix: Some(if is_manual_build_dir { "docs-site/manual" } else { "docs-site" }),
        scan_secrets_text: true,
        ..Default::default()
    };
    let mut c = crate::release_scan::scan_dist_tree_combined(Some(catalog), out_dir, &cfg, |rel| {
        !static_assets_only || !has_ext_ci(Path::new(rel), &["html", "htm"])
    })?;
    c.brand_hits.sort();
    c.brand_hits.dedup();
    if !c.brand_hits.is_empty() {
        let preview: Vec<String> = c.brand_hits.iter().take(20).map(|h| format!("{}:{}: `{}`", h.path, h.line, h.brand)).collect();
        return Err(format!("brands scanner found {} violation(s) in generated docs-site: {}", c.brand_hits.len(), preview.join("; ")));
    }
    if let Some(first) = c.cleanroom_hits.first() {
        return Err(format!(
            "cleanroom scanner found {} violation(s) in generated docs-site (first: {}:{}: `{}`)",
            c.cleanroom_hits.len(),
            first.path,
            first.line,
            first.signature
        ));
    }
    let asset_v: Vec<_> = c
        .asset_violations
        .into_iter()
        .filter(|v| !(v.contains("unattributed asset in release package") && v.split(':').next().is_some_and(html_audit::is_generated_wf_img)))
        .collect();
    if let Some(first) = asset_v.first() {
        return Err(format!("assets scanner found {} violation(s) in generated docs-site (first: {first})", asset_v.len()));
    }
    if let Some(first) = c.secret_hits.first() {
        return Err(format!("secrets scanner found {} violation(s) in generated docs-site (first: {first})", c.secret_hits.len()));
    }
    Ok(())
}

#[cfg(test)]
#[path = "../verify_tests.rs"]
mod tests;
