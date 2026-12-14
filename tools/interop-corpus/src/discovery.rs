//! Corpus root/ledger git-ignore validation, `provenance.tsv` parsing, and bounded filesystem discovery.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};

use xtask::scan_util::{lower_ext, norm_rel, rel_slash};

use crate::CORPUS_ENV_VAR;

/// Validate that a directory is safe to use as an external interop corpus:
/// - must exist and be a directory
/// - if located inside any git repository (including `workspace_root`), `git check-ignore` must
///   confirm it is ignored AND `git ls-files` must report zero tracked files beneath it.
pub fn validate_corpus_root(workspace_root: &Path, corpus_dir: &Path) -> Result<PathBuf, String> {
    if !corpus_dir.exists() {
        return Err(format!("interop corpus directory does not exist (set {CORPUS_ENV_VAR} or populate the local gitignored corpus)"));
    }
    let canon_corpus = std::fs::canonicalize(corpus_dir).map_err(|e| format!("canonicalize corpus root: {e}"))?;
    if !canon_corpus.is_dir() {
        return Err(String::from("interop corpus path is not a directory"));
    }
    verify_untracked_gitignored_if_in_repo(workspace_root, &canon_corpus, "corpus")?;
    Ok(canon_corpus)
}

/// Validate that an `--observe` ledger output directory is gitignored and untracked whenever it
/// falls inside a git repository.
pub fn validate_ledger_dir(workspace_root: &Path, ledger_dir: &Path) -> Result<(), String> {
    let probe = find_existing_ancestor(ledger_dir)?;
    let canon_probe = std::fs::canonicalize(&probe).map_err(|e| format!("canonicalize ledger ancestor: {e}"))?;
    let suffix = ledger_dir.strip_prefix(&probe).map_err(|e| format!("ledger suffix: {e}"))?;
    let mut full_target = canon_probe;
    for comp in suffix.components() {
        match comp {
            Component::CurDir => {}
            Component::Normal(seg) => full_target.push(seg),
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(String::from("refusing to run: observation ledger path contains forbidden traversal component"));
            }
        }
    }
    verify_untracked_gitignored_if_in_repo(workspace_root, &full_target, "observation ledger")
}

fn find_existing_ancestor(path: &Path) -> Result<PathBuf, String> {
    let mut cur = path.to_path_buf();
    loop {
        if cur.exists() {
            return Ok(cur);
        }
        let Some(parent) = cur.parent() else {
            return Err(String::from("path has no existing ancestor directory"));
        };
        cur = parent.to_path_buf();
    }
}

fn verify_untracked_gitignored_if_in_repo(workspace_root: &Path, target: &Path, label: &str) -> Result<(), String> {
    let mut repos_to_check = Vec::new();
    if let Ok(canon_ws) = std::fs::canonicalize(workspace_root)
        && target.starts_with(&canon_ws)
    {
        repos_to_check.push(canon_ws);
    }
    let probe_dir = if target.is_dir() { target.to_path_buf() } else { find_existing_ancestor(target)? };
    if let Some(git_top) = git_toplevel(&probe_dir)
        && let Ok(canon_top) = std::fs::canonicalize(&git_top)
        && !repos_to_check.contains(&canon_top)
    {
        repos_to_check.push(canon_top);
    }

    for repo_root in repos_to_check {
        let Ok(rel) = target.strip_prefix(&repo_root) else {
            continue;
        };
        let rel_str = rel.to_string_lossy().replace('\\', "/");
        if rel_str.is_empty() {
            return Err(format!("refusing to use git repository root as {label} path"));
        }
        let tracked = xtask::dev_tool_command("git")
            .current_dir(&repo_root)
            .args(["ls-files", "-z", "--", &rel_str])
            .wall_timeout(std::time::Duration::from_secs(30))
            .idle_timeout(std::time::Duration::from_secs(15))
            .run()
            .map_err(|e| format!("git ls-files for {label}: {e}"))?;
        if !tracked.success {
            return Err(format!("git ls-files failed while validating {label} path"));
        }
        if !tracked.stdout.is_empty() {
            return Err(format!("refusing to run: repo-internal {label} path contains tracked git files"));
        }
        let ignored = xtask::dev_tool_command("git")
            .current_dir(&repo_root)
            .args(["check-ignore", "-q", "--", &rel_str])
            .wall_timeout(std::time::Duration::from_secs(30))
            .idle_timeout(std::time::Duration::from_secs(15))
            .run()
            .map_err(|e| format!("git check-ignore for {label}: {e}"))?;
        if !ignored.success {
            return Err(format!("refusing to run: repo-internal {label} path is not gitignored (`git check-ignore` failed)"));
        }
    }
    Ok(())
}

fn git_toplevel(dir: &Path) -> Option<PathBuf> {
    let out = xtask::dev_tool_command("git")
        .current_dir(dir)
        .args(["rev-parse", "--show-toplevel"])
        .wall_timeout(std::time::Duration::from_secs(15))
        .idle_timeout(std::time::Duration::from_secs(10))
        .run()
        .ok()?;
    if !out.success {
        return None;
    }
    let text = std::str::from_utf8(&out.stdout).ok()?.trim();
    (!text.is_empty()).then(|| PathBuf::from(text))
}

/// Format class of a discovered corpus file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum InteropFormat {
    Pzfx,
    ZipArchive,
    BinaryPzf,
}

impl InteropFormat {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Pzfx => ".pzfx",
            Self::ZipArchive => ".prism",
            Self::BinaryPzf => ".pzf (PCFF binary)",
        }
    }
}

/// Single parsed entry from `provenance.tsv`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProvenanceEntry {
    pub source: String,
    pub record_id: String,
    pub licence: String,
    pub expected_bytes: Option<u64>,
    pub expected_sha256: String,
}

/// Parse `provenance.tsv` content (supporting LF and CRLF) keyed by normalized relative path.
pub fn parse_provenance_tsv(text: &str) -> Result<BTreeMap<String, ProvenanceEntry>, String> {
    let mut lines = text.lines();
    let Some(header_line) = lines.next() else {
        return Ok(BTreeMap::new());
    };
    let headers: Vec<String> = header_line.split('\t').map(|h| h.trim().to_ascii_lowercase()).collect();
    let col_idx = |names: &[&str]| -> Option<usize> { headers.iter().position(|h| names.iter().any(|n| h == n)) };
    let source_i = col_idx(&["source"]).ok_or_else(|| String::from("provenance.tsv missing `source` column"))?;
    let path_i = col_idx(&["path"]).ok_or_else(|| String::from("provenance.tsv missing `path` column"))?;
    let sha_i = col_idx(&["sha256", "sha-256"]).ok_or_else(|| String::from("provenance.tsv missing `sha256` column"))?;
    let id_i = col_idx(&["id", "record_id"]);
    let doi_i = col_idx(&["doi"]);
    let licence_i = col_idx(&["licence", "license"]);
    let bytes_i = col_idx(&["bytes", "size"]);

    let mut out = BTreeMap::new();
    for (idx, line) in lines.enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        let get_col = |opt: Option<usize>| -> &str { opt.and_then(|i| cols.get(i)).map_or("", |s| s.trim()) };
        let source = get_col(Some(source_i));
        let raw_path = get_col(Some(path_i));
        let sha = get_col(Some(sha_i)).to_ascii_lowercase();
        if raw_path.is_empty() {
            return Err(format!("provenance.tsv line {}: empty path column", idx + 2));
        }
        let norm_path = norm_rel(raw_path);
        if out.contains_key(&norm_path) {
            return Err(format!("provenance.tsv line {}: duplicate path `{norm_path}`", idx + 2));
        }
        let id = get_col(id_i);
        let doi = get_col(doi_i);
        let record_id = if !id.is_empty() {
            format!("{source}:{id}")
        } else if !doi.is_empty() {
            format!("{source}:{doi}")
        } else {
            source.to_owned()
        };
        let licence_raw = get_col(licence_i);
        let licence = if licence_raw.is_empty() { String::from("unspecified") } else { licence_raw.to_owned() };
        let expected_bytes = {
            let b = get_col(bytes_i);
            if b.is_empty() {
                None
            } else {
                Some(b.parse::<u64>().map_err(|_| format!("provenance.tsv line {}: invalid integer in bytes column `{b}`", idx + 2))?)
            }
        };
        out.insert(norm_path, ProvenanceEntry { source: source.to_owned(), record_id, licence, expected_bytes, expected_sha256: sha });
    }
    Ok(out)
}

/// Discovered file ready for verification and observation.
#[derive(Debug, Clone)]
pub struct DiscoveredFile {
    pub rel_path: String,
    pub abs_path: PathBuf,
    pub declared_format: InteropFormat,
}

/// Result of recursively scanning the corpus root directory.
#[derive(Debug, Clone, Default)]
pub struct DiscoveredCorpus {
    pub files: Vec<DiscoveredFile>,
    pub skipped_dotfiles: usize,
    pub skipped_manifests_and_logs: usize,
    pub skipped_partial_downloads: usize,
    pub skipped_other_non_format: usize,
}

/// Walk `canon_root`, rejecting any symlink escaping `canon_root` (or broken symlinks), skipping
/// dotfiles and non-format files.
pub fn discover_corpus_files(canon_root: &Path) -> Result<DiscoveredCorpus, String> {
    let mut out = DiscoveredCorpus::default();
    let mut visited_dirs = BTreeSet::new();
    visited_dirs.insert(canon_root.to_path_buf());
    walk_corpus_dir(canon_root, canon_root, &mut visited_dirs, &mut out)?;
    out.files.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
    Ok(out)
}

fn walk_corpus_dir(canon_root: &Path, dir: &Path, visited_dirs: &mut BTreeSet<PathBuf>, out: &mut DiscoveredCorpus) -> Result<(), String> {
    let mut children = Vec::new();
    let entries = std::fs::read_dir(dir).map_err(|e| format!("read corpus dir: {e}"))?;
    for entry in entries {
        children.push(entry.map_err(|e| format!("corpus dir entry: {e}"))?.path());
    }
    children.sort();
    for path in children {
        let meta = std::fs::symlink_metadata(&path).map_err(|e| format!("stat corpus entry: {e}"))?;
        let is_symlink = meta.file_type().is_symlink();
        let resolved_meta = if is_symlink {
            let target = std::fs::canonicalize(&path).map_err(|_| String::from("refusing to run: corpus contains broken or unresolvable symlink"))?;
            if !target.starts_with(canon_root) {
                return Err(String::from("refusing to run: corpus contains symlink escaping corpus root"));
            }
            std::fs::metadata(&target).map_err(|e| format!("stat symlink target: {e}"))?
        } else {
            meta
        };

        let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if file_name.starts_with('.') {
            out.skipped_dotfiles += 1;
            continue;
        }
        if resolved_meta.is_dir() {
            let canon_dir = std::fs::canonicalize(&path).map_err(|e| format!("canonicalize corpus subdir: {e}"))?;
            if !canon_dir.starts_with(canon_root) {
                return Err(String::from("refusing to run: corpus subdirectory escapes corpus root"));
            }
            if visited_dirs.insert(canon_dir) {
                walk_corpus_dir(canon_root, &path, visited_dirs, out)?;
            }
            continue;
        }
        if !resolved_meta.is_file() {
            continue;
        }
        let rel_path = rel_slash(canon_root, &path)?;
        let ext = lower_ext(&rel_path);
        if rel_path.to_ascii_lowercase().ends_with(".prism") {
            out.files.push(DiscoveredFile { rel_path, abs_path: path, declared_format: InteropFormat::ZipArchive });
            continue;
        }
        match ext.as_str() {
            "pzfx" => out.files.push(DiscoveredFile { rel_path, abs_path: path, declared_format: InteropFormat::Pzfx }),
            "pzf" => out.files.push(DiscoveredFile { rel_path, abs_path: path, declared_format: InteropFormat::BinaryPzf }),
            "part" | "tmp" | "crdownload" | "download" | "partial" => out.skipped_partial_downloads += 1,
            "tsv" | "csv" | "log" | "txt" | "json" | "md" | "sh" | "py" | "yaml" | "yml" => out.skipped_manifests_and_logs += 1,
            _ => out.skipped_other_non_format += 1,
        }
    }
    Ok(())
}

pub(crate) fn read_bounded_bytes(path: &Path, limit: usize) -> Result<Vec<u8>, String> {
    curvebook_platform::fs::read_regular_file_bytes(path, limit).map_err(|e| format!("read corpus file: {e}"))
}
