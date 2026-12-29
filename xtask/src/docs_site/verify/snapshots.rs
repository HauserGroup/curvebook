//! Manual snapshot integrity, committed-output guards, and root landing-page audits.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Duration;

use curvebook_platform::read_regular_file_bytes;

use super::html_audit::{
    PageFacts, audit_single_html, check_cached_html_fragment, check_page_map_links_and_fragments, check_unique_titles_and_descriptions,
    is_external_url, is_forbidden_uri_scheme, is_generated_wf_img, resolve_relative_segments, split_href_fragment, verify_same_page_anchor,
};
use crate::scan_util::{collect_files_no_symlinks, has_ext_ci, is_real_dir, is_regular_file, read_dir_paths_sorted};

const MAX_SNAPSHOT_FILE_BYTES: usize = 32 * 1024 * 1024;
const DOCS_SYMLINK_ERR: &str = "symlinks are forbidden inside documentation directories";

pub(crate) type SnapshotDir = ((u64, u64), String);

pub fn check_no_committed_manual_html(root: &Path) -> Result<(), String> {
    let manual_dir = root.join("docs/manual");
    let Ok(meta) = std::fs::symlink_metadata(&manual_dir) else { return Ok(()) };
    if meta.file_type().is_symlink() {
        return Err(String::from("docs/manual must not be a symlink"));
    }
    if !meta.file_type().is_dir() {
        return Ok(());
    }
    let mut files = Vec::new();
    collect_files_no_symlinks(&manual_dir, &manual_dir, DOCS_SYMLINK_ERR, &mut files)?;
    let mut htmls: Vec<String> = files.into_iter().filter(|r| has_ext_ci(Path::new(r), &["html", "htm"])).collect();
    if htmls.is_empty() {
        return Ok(());
    }
    htmls.sort();
    Err(format!(
        "docs/manual/ contains {} HTML file(s) (e.g. {}); manual HTML must not be committed under docs/manual/",
        htmls.len(),
        htmls.iter().take(5).cloned().collect::<Vec<_>>().join(", ")
    ))
}

pub fn check_no_committed_generated_site_files(root: &Path) -> Result<(), String> {
    let found: Vec<String> = crate::pages_site::GENERATED_SITE_FILES
        .iter()
        .filter(|rel| std::fs::symlink_metadata(root.join("docs").join(rel)).is_ok())
        .map(|rel| format!("docs/{rel}"))
        .collect();
    if found.is_empty() { Ok(()) } else { Err(format!("generated site file(s) {} must not be committed under docs/", found.join(", "))) }
}

fn audit_snapshot_dir_on_disk(root: &Path, snap_dir: &Path, snap_name: &str) -> Result<BTreeMap<String, Vec<u8>>, String> {
    if !is_real_dir(snap_dir) {
        return Err(format!("{}: manual snapshot must be a regular non-symlink directory", snap_dir.display()));
    }
    let (mut rel_files, mut file_bytes, mut facts) = (Vec::new(), BTreeMap::new(), BTreeMap::new());
    collect_files_no_symlinks(snap_dir, snap_dir, DOCS_SYMLINK_ERR, &mut rel_files)?;
    for rel in rel_files {
        let bytes = read_regular_file_bytes(&snap_dir.join(&rel), MAX_SNAPSHOT_FILE_BYTES).map_err(|e| format!("read {rel}: {e}"))?;
        if has_ext_ci(Path::new(&rel), &["html", "htm"]) {
            let html = String::from_utf8(bytes.clone()).map_err(|_| format!("{snap_name}/{rel}: snapshot HTML is not valid UTF-8"))?;
            facts.insert(rel.clone(), audit_single_html(&format!("{snap_name}/{rel}"), &html)?);
        }
        file_bytes.insert(rel, bytes);
    }
    if facts.is_empty() {
        return Err(format!("{}: manual snapshot contains no HTML pages", snap_dir.display()));
    }
    check_unique_titles_and_descriptions(&facts)?;
    check_page_map_links_and_fragments(root, snap_dir, true, &facts)?;
    Ok(file_bytes)
}

fn check_snapshot_manifest(root: &Path, manifest_path: &Path) -> Result<String, String> {
    if !is_regular_file(manifest_path) {
        return Err(format!("{}: snapshot manifest must be a regular non-symlink file", manifest_path.display()));
    }
    let raw = std::fs::read_to_string(manifest_path).map_err(|e| format!("read {}: {e}", manifest_path.display()))?;
    let val: serde_json::Value = serde_json::from_str(&raw).map_err(|e| format!("parse {}: {e}", manifest_path.display()))?;
    let version = val.get("version").and_then(serde_json::Value::as_str).ok_or_else(|| format!("{}: missing `version`", manifest_path.display()))?;
    let is_ws = val.get("source").and_then(serde_json::Value::as_str) == Some("workspace");
    let commit = match val.get("commit") {
        Some(serde_json::Value::String(s)) => Some(s.as_str()),
        Some(serde_json::Value::Null) | None if is_ws => None,
        _ => return Err(format!("{}: missing `commit`", manifest_path.display())),
    };
    if let Some(sha) = commit {
        if sha.len() != 40 || !sha.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
            return Err(format!("{}: `commit` `{sha}` must be a 40-hex SHA", manifest_path.display()));
        }
        if !is_ws {
            for tag in [format!("v{version}"), version.to_owned()] {
                if let Some(tag_sha) = resolve_git_tag_commit(root, &tag)?
                    && tag_sha != sha
                {
                    return Err(format!(
                        "{}: manifest commit `{sha}` does not match release tag `{tag}` commit `{tag_sha}`",
                        manifest_path.display()
                    ));
                }
            }
        }
    }
    Ok(raw)
}

pub(crate) fn collect_snapshot_dirs(manual_dir: &Path, symlink_ctx: Option<&str>) -> Result<Vec<SnapshotDir>, String> {
    let mut snapshots = Vec::new();
    for path in read_dir_paths_sorted(manual_dir)? {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if let Some(ver) = crate::pages_site::parse_minor_dir_version(&name) {
            let meta = std::fs::symlink_metadata(&path).map_err(|e| format!("stat {}: {e}", path.display()))?;
            let mp = path.join("manifest.json");
            if let Some(ctx) = symlink_ctx {
                if meta.file_type().is_symlink() {
                    return Err(format!("{}: symlinked snapshot directory is forbidden{ctx}", path.display()));
                }
                if std::fs::symlink_metadata(&mp).is_ok_and(|m| m.file_type().is_symlink()) {
                    return Err(format!("{}: symlinked snapshot manifest is forbidden{ctx}", mp.display()));
                }
            }
            if !meta.file_type().is_symlink() && meta.file_type().is_dir() && is_regular_file(&mp) {
                snapshots.push((ver, name));
            }
        }
    }
    snapshots.sort_by_key(|(v, _)| *v);
    Ok(snapshots)
}

pub fn check_manual_snapshots(root: &Path, manual_dir: &Path) -> Result<(), String> {
    if !is_real_dir(manual_dir) {
        return Err(format!("manual build directory `{}` does not exist", manual_dir.display()));
    }
    let snapshots = collect_snapshot_dirs(manual_dir, Some(""))?;
    let latest_dir = manual_dir.join("latest");
    let has_latest = std::fs::symlink_metadata(&latest_dir).is_ok();
    if !has_latest && snapshots.is_empty() {
        return Err(format!("manual build directory `{}` contains neither `latest/` nor `v<major>.<minor>/manifest.json`", manual_dir.display()));
    }
    let mut newest_snap_info: Option<(String, String, BTreeMap<String, Vec<u8>>)> = None;
    for (_, snap) in &snapshots {
        let manifest = check_snapshot_manifest(root, &manual_dir.join(snap).join("manifest.json"))?;
        let bytes = audit_snapshot_dir_on_disk(root, &manual_dir.join(snap), snap)?;
        newest_snap_info = Some((snap.clone(), manifest, bytes));
    }
    let expected_latest_href = if has_latest {
        if !is_real_dir(&latest_dir) {
            return Err(format!("{}: `latest/` must be a regular non-symlink directory", latest_dir.display()));
        }
        let latest_manifest = check_snapshot_manifest(root, &latest_dir.join("manifest.json"))?;
        let latest_bytes = audit_snapshot_dir_on_disk(root, &latest_dir, "latest")?;
        if let Some((newest_name, newest_manifest, newest_bytes)) = &newest_snap_info
            && latest_manifest == *newest_manifest
            && latest_bytes != *newest_bytes
        {
            return Err(format!("snapshot `latest/` does not match `{newest_name}/` despite identical manifest.json"));
        }
        String::from("latest/index.html")
    } else {
        let newest_dir = snapshots.last().map(|(_, name)| name.as_str()).unwrap_or("latest");
        format!("{newest_dir}/index.html")
    };
    let index_path = manual_dir.join("index.html");
    if !is_regular_file(&index_path) {
        return Err(format!("{} must be a regular non-symlink file", index_path.display()));
    }
    let idx_facts =
        audit_single_html("manual/index.html", &std::fs::read_to_string(&index_path).map_err(|e| format!("read {}: {e}", index_path.display()))?)?;
    if !idx_facts.hrefs.iter().any(|h| h == &expected_latest_href) {
        return Err(format!("{} must link to `{expected_latest_href}`", index_path.display()));
    }
    for (_, snap) in &snapshots {
        let snap_href = format!("{snap}/index.html");
        if !idx_facts.hrefs.iter().any(|h| h == &snap_href) {
            return Err(format!("{} must link to `{snap_href}`", index_path.display()));
        }
    }
    Ok(())
}

pub fn check_root_pages(root: &Path, manual_dir: &Path) -> Result<(), String> {
    let (docs_dir, required) = (root.join("docs"), ["index.html", "privacy.html", "manual/index.html"]);
    let mut pages: Vec<&str> = required.to_vec();
    pages.extend(
        super::super::seo::LANDING_PAGES
            .iter()
            .copied()
            .filter(|p| !required.contains(p))
            .chain(["404.html"])
            .filter(|s| is_regular_file(&docs_dir.join(s))),
    );
    let mut audited = BTreeMap::new();
    for rel in pages {
        let full = rel.strip_prefix("manual/").map_or_else(|| docs_dir.join(rel), |m| manual_dir.join(m));
        let html = std::fs::read_to_string(&full).map_err(|e| format!("read {}: {e}", full.display()))?;
        if !matches!(rel, "index.html" | "404.html") && !html.contains("itemtype=\"https://schema.org/BreadcrumbList\"") {
            return Err(format!("docs/{rel}: missing schema.org/BreadcrumbList breadcrumbs"));
        }
        audited.insert(rel.to_owned(), audit_single_html(&format!("docs/{rel}"), &html)?);
    }
    check_unique_titles_and_descriptions(&audited)?;
    let mut cache = BTreeMap::new();
    for (rel, pf) in &audited {
        for raw in pf.local_targets() {
            if is_external_url(raw) || is_forbidden_uri_scheme(raw) {
                return Err(format!("docs/{rel}: external or forbidden link target `{raw}`"));
            }
            verify_docs_relative_target(&docs_dir, manual_dir, rel, raw, pf, &audited, &mut cache)?;
        }
    }
    Ok(())
}

fn verify_docs_relative_target(
    docs_dir: &Path,
    manual_dir: &Path,
    from_rel: &str,
    raw_ref: &str,
    from_facts: &PageFacts,
    audited: &BTreeMap<String, PageFacts>,
    cache: &mut BTreeMap<String, BTreeSet<String>>,
) -> Result<(), String> {
    let (target_part, frag_part) = split_href_fragment(raw_ref);
    if target_part.is_empty() {
        return verify_same_page_anchor(&format!("docs/{from_rel}"), &from_facts.ids, frag_part);
    }
    let target_part = if from_rel == "404.html" && target_part.starts_with('/') {
        let bp = crate::pages_site::site_base_path();
        let stripped =
            target_part.strip_prefix(bp).ok_or_else(|| format!("docs/404.html: root-absolute target `{raw_ref}` must start with `{bp}`"))?;
        if stripped.is_empty() { "index.html" } else { stripped }
    } else {
        target_part
    };
    let resolved =
        resolve_relative_segments(from_rel, target_part).ok_or_else(|| format!("docs/{from_rel}: root-absolute target `{raw_ref}` is forbidden"))?;
    let resolved = if resolved.is_empty() { String::from("index.html") } else { resolved };
    if resolved.starts_with("..") {
        return Err(format!("docs/{from_rel}: relative target `{raw_ref}` escapes `docs/` root (`{resolved}`)"));
    }
    let target_path = if let Some(m) = resolved.strip_prefix("manual/") {
        manual_dir.join(m)
    } else if crate::pages_site::GENERATED_SITE_FILES.contains(&resolved.as_str()) {
        manual_dir.join(crate::pages_site::MANUAL_ROOT_SUBDIR).join(&resolved)
    } else {
        docs_dir.join(&resolved)
    };
    if !is_generated_wf_img(&resolved) && !is_regular_file(&target_path) {
        return Err(format!("docs/{from_rel}: broken relative target `{raw_ref}` (missing `{}`)", target_path.display()));
    }
    if let Some(frag) = frag_part
        && resolved.ends_with(".html")
    {
        if let Some(known) = audited.get(&resolved) {
            return if known.ids.contains(frag) {
                Ok(())
            } else {
                Err(format!("docs/{from_rel}: broken fragment `{raw_ref}` (missing `#{frag}` in `docs/{resolved}`)"))
            };
        }
        let label = if resolved.starts_with("manual/") { resolved.clone() } else { format!("docs/{resolved}") };
        check_cached_html_fragment(&target_path, &resolved, &label, frag, cache, || {
            format!("docs/{from_rel}: broken fragment `{raw_ref}` (missing `#{frag}` in `{resolved}`)")
        })?;
    }
    Ok(())
}

fn resolve_git_tag_commit(root: &Path, tag: &str) -> Result<Option<String>, String> {
    let refspec = format!("refs/tags/{tag}^{{commit}}");
    let out = crate::dev_tool_command("git")
        .current_dir(root)
        .args(["rev-parse", "--verify", "--quiet", &refspec])
        .wall_timeout(Duration::from_secs(30))
        .idle_timeout(Duration::from_secs(10))
        .run()
        .map_err(|e| format!("git rev-parse {refspec}: {e}"))?;
    Ok(out.success.then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned()).filter(|s| !s.is_empty()))
}
