//! Shared file-tree walking, HTML/TOML parsing, text-normalization, identifier matching, and test
//! fixture helpers for `xtask` scanners and static-site checks.

use std::fmt::Display;
use std::path::{Path, PathBuf};

use crate::rust_lex::{RustLexer, is_ident_byte};
use crate::text_decode::{decode_utf8_or_utf16, unescape_html_attr};

pub(crate) const ZIP_CONTAINER_EXTS: &[&str] = &["zip", "curvebook", "cbtemplate", "prism", "pzf", "xlsx"];
pub(crate) const MAX_DIST_SCAN_BYTES: usize = 256 * 1024 * 1024;
pub(crate) const MAX_ARCHIVE_DEPTH: usize = 2;
pub(crate) const MAX_INFLATE_BYTES: usize = 1_048_576;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DistScanStats {
    pub files: usize,
    pub archive_entries: usize,
}

pub(crate) fn words_has(list: &str, needle: &str) -> bool {
    !needle.is_empty() && list.split_ascii_whitespace().any(|w| w == needle)
}

pub fn norm_rel(path: &str) -> String {
    let n = path.replace('\\', "/");
    n.strip_prefix("./").unwrap_or(&n).to_owned()
}

/// Skip hidden dirs, the workspace-root `target`/`dist`/`corpus` output dirs and nested Cargo target
/// dirs (marked by `CACHEDIR.TAG`), never same-named source modules such as `crates/math/src/dist/` (CB-1133).
pub(crate) fn skip_workspace_dir(root: &Path, path: &Path) -> bool {
    path.file_name().and_then(|n| n.to_str()).is_some_and(|s| {
        s.starts_with('.')
            || (path.parent() == Some(root) && matches!(s, "target" | "dist" | "corpus"))
            || (s == "target" && path.join("CACHEDIR.TAG").is_file())
    })
}

pub(crate) fn has_common_binary_magic(bytes: &[u8]) -> bool {
    const MAGICS: &[&[u8]] = &[
        b"\x89PNG\r\n\x1a\n",
        b"GIF8",
        b"PK\x03\x04",
        b"PK\x05\x06",
        b"%PDF-",
        b"\x00asm",
        b"\x7FELF",
        b"\x1F\x8B",
        b"wOF2",
        b"OTTO",
        b"\x00\x01\x00\x00",
        b"II*\x00",
        b"MM\x00*",
        b"\x00\x00\x00\x01Bud1",
        b"icns",
    ];
    MAGICS.iter().any(|sig| bytes.starts_with(sig))
}

fn strip_nul_bytes(bytes: &[u8]) -> Vec<u8> {
    bytes.iter().copied().filter(|&b| b != 0).collect()
}

fn strip_nul_bytes_lossy(bytes: &[u8]) -> String {
    String::from_utf8_lossy(&strip_nul_bytes(bytes)).into_owned()
}

pub(crate) fn decode_scannable_text(bytes: &[u8], strip_nul_on_fallback: bool, is_binary: impl FnOnce(&[u8]) -> bool) -> Option<String> {
    if let Ok(Some(text)) = decode_utf8_or_utf16(bytes) {
        return Some(text);
    }
    if is_binary(bytes) {
        return None;
    }
    Some(if strip_nul_on_fallback { strip_nul_bytes_lossy(bytes) } else { String::from_utf8_lossy(bytes).into_owned() })
}

pub(crate) fn decode_text_or_skip(path: &str, bytes: &[u8], skip_if_binary: bool) -> Result<Option<String>, String> {
    match decode_utf8_or_utf16(bytes) {
        Ok(Some(text)) => Ok(Some(text)),
        Err(err) => Err(format!("cannot scan {path}: {err}")),
        Ok(None) if skip_if_binary => Ok(None),
        Ok(None) => Err(format!("cannot scan {path}: file is not valid UTF-8 or UTF-16")),
    }
}

pub(crate) fn visit_lossy_text_with_nul_fallback(bytes: &[u8], mut on_text: impl FnMut(&str)) {
    if let Ok(Some(decoded)) = decode_utf8_or_utf16(bytes) {
        on_text(&decoded);
        return;
    }
    on_text(&String::from_utf8_lossy(bytes));
    if bytes.contains(&0) {
        on_text(&strip_nul_bytes_lossy(bytes));
    }
}

pub(crate) fn visit_ascii_graphic_runs(bytes: &[u8], min_len: usize, mut on_run: impl FnMut(&str)) {
    let mut idx = 0usize;
    while let Some(&b) = bytes.get(idx) {
        if !(b.is_ascii_graphic() || b == b' ') {
            idx += 1;
            continue;
        }
        let start = idx;
        while bytes.get(idx).is_some_and(|&c| c.is_ascii_graphic() || c == b' ') {
            idx += 1;
        }
        if idx - start >= min_len
            && let Some(slice) = bytes.get(start..idx)
            && let Ok(run) = std::str::from_utf8(slice)
        {
            on_run(run);
        }
    }
}

pub(crate) fn visit_ascii_runs_with_nul_fallback(bytes: &[u8], min_len: usize, mut on_run: impl FnMut(&str)) {
    visit_ascii_graphic_runs(bytes, min_len, &mut on_run);
    if bytes.contains(&0) {
        visit_ascii_graphic_runs(&strip_nul_bytes(bytes), min_len, &mut on_run);
    }
}

fn read_bounded_inflate<R: std::io::Read>(r: R) -> Result<Vec<u8>, ()> {
    use std::io::Read as _;
    let mut out = Vec::new();
    r.take((MAX_INFLATE_BYTES + 1) as u64).read_to_end(&mut out).map_err(|_| ())?;
    (out.len() <= MAX_INFLATE_BYTES).then_some(out).ok_or(())
}

pub(crate) fn inflate_gzip_bounded(gz: &[u8]) -> Result<Vec<u8>, ()> {
    read_bounded_inflate(flate2::read::GzDecoder::new(gz))
}

pub(crate) fn inflate_zlib_bounded(zlib: &[u8]) -> Result<Vec<u8>, ()> {
    read_bounded_inflate(flate2::read::ZlibDecoder::new(zlib))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WordBoundary {
    Any,
    NonAlnum,
    NonIdent,
}

fn boundary_ok(byte: Option<u8>, rule: WordBoundary) -> bool {
    match (rule, byte) {
        (WordBoundary::Any, _) | (_, None) => true,
        (WordBoundary::NonAlnum, Some(b)) => !b.is_ascii_alphanumeric(),
        (WordBoundary::NonIdent, Some(b)) => !is_ident_byte(b),
    }
}

fn visit_bounded_spans(haystack: &str, needle: &str, left: WordBoundary, right: WordBoundary, mut on_span: impl FnMut(usize, usize) -> bool) {
    if needle.is_empty() {
        return;
    }
    let (bytes, mut start) = (haystack.as_bytes(), 0usize);
    while let Some(rel) = haystack.get(start..).and_then(|s| s.find(needle)) {
        let (pos, end) = (start + rel, start + rel + needle.len());
        if boundary_ok(pos.checked_sub(1).and_then(|i| bytes.get(i).copied()), left)
            && boundary_ok(bytes.get(end).copied(), right)
            && on_span(pos, end)
        {
            return;
        }
        start = pos + haystack.get(pos..).and_then(|s| s.chars().next()).map_or(1, char::len_utf8);
    }
}

pub(crate) fn collect_bounded_spans(haystack: &str, needle: &str, left: WordBoundary, right: WordBoundary, out: &mut Vec<(usize, usize)>) {
    visit_bounded_spans(haystack, needle, left, right, |pos, end| (out.push((pos, end)), false).1);
}

pub(crate) fn contains_bounded_span(haystack: &str, needle: &str, left: WordBoundary, right: WordBoundary) -> bool {
    let mut found = false;
    visit_bounded_spans(haystack, needle, left, right, |_, _| (found = true, true).1);
    found
}

pub(crate) fn contains_ascii_word(haystack: &str, word: &str) -> bool {
    contains_bounded_span(haystack, word, WordBoundary::NonAlnum, WordBoundary::NonAlnum)
}

pub(crate) struct PrefixedTokenRule {
    pub(crate) prefixes: &'static [&'static str],
    pub(crate) reject_hyphen_left: bool,
    pub(crate) min_tail: usize,
    pub(crate) allow_hyphen_in_tail: bool,
    pub(crate) kind: &'static str,
}

pub(crate) fn match_prefixed_token_rules(line: &str, rules: &[PrefixedTokenRule]) -> Option<&'static str> {
    let bytes = line.as_bytes();
    for rule in rules {
        for &prefix in rule.prefixes {
            let mut start = 0usize;
            while let Some(rel) = line.get(start..).and_then(|s| s.find(prefix)) {
                let pos = start + rel;
                let left_ok = pos
                    .checked_sub(1)
                    .and_then(|k| bytes.get(k))
                    .is_none_or(|&b| !b.is_ascii_alphanumeric() && b != b'_' && (!rule.reject_hyphen_left || b != b'-'));
                let tail_len = bytes.get(pos + prefix.len()..).map_or(0, |s| {
                    s.iter().take_while(|&&b| b.is_ascii_alphanumeric() || b == b'_' || (rule.allow_hyphen_in_tail && b == b'-')).count()
                });
                if left_ok && tail_len >= rule.min_tail {
                    return Some(rule.kind);
                }
                start = pos + 1;
            }
        }
    }
    None
}

pub(crate) fn extract_rust_string_literals(src: &str) -> Vec<(usize, String)> {
    let (mut lex, mut lits) = (RustLexer::new(src), Vec::new());
    while !lex.is_eof() {
        if lex.try_read_comment().is_some() || lex.try_skip_char_literal() {
        } else if let Some(lit) = lex.try_read_raw_string().or_else(|| lex.try_read_quoted_string()) {
            lits.push((lit.start_line, lit.text));
        } else {
            lex.advance_one();
        }
    }
    lits
}

pub(crate) fn report_gate_result<T: Display>(ok_summary: impl FnOnce() -> String, err_heading: &str, findings: &[T]) -> Result<(), String> {
    if findings.is_empty() {
        println!("{}", ok_summary());
        return Ok(());
    }
    Err(format_error_list(err_heading, findings))
}

// ---------- Shared Markdown fence & table helpers ----------

#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct MarkdownFence(Option<char>);

impl MarkdownFence {
    pub(crate) const fn is_open(self) -> bool {
        self.0.is_some()
    }

    pub(crate) fn update(&mut self, trimmed: &str) -> bool {
        let Some(c) = trimmed.starts_with("```").then_some('`').or_else(|| trimmed.starts_with("~~~").then_some('~')) else {
            return false;
        };
        match self.0 {
            Some(active) if active == c => self.0 = None,
            None => self.0 = Some(c),
            _ => {}
        }
        true
    }
}

pub(crate) fn iter_markdown_lines_outside_fences(md: &str) -> Vec<(usize, &str)> {
    let (mut fence, mut out) = (MarkdownFence::default(), Vec::new());
    for (idx, line) in md.lines().enumerate() {
        let trimmed = line.trim();
        if !fence.update(trimmed) && !fence.is_open() {
            out.push((idx + 1, line));
        }
    }
    out
}

pub(crate) fn is_md_table_row(trimmed: &str) -> bool {
    trimmed.starts_with('|') && trimmed.len() > 1
}

pub(crate) fn split_md_table_cells(trimmed: &str) -> Vec<&str> {
    let inner = trimmed.strip_prefix('|').unwrap_or(trimmed);
    inner.strip_suffix('|').unwrap_or(inner).split('|').collect()
}

pub(crate) fn is_md_table_separator(trimmed: &str) -> bool {
    is_md_table_row(trimmed) && {
        let cells = split_md_table_cells(trimmed);
        !cells.is_empty()
            && cells.iter().all(|c| {
                let c = c.trim();
                !c.is_empty() && c.contains('-') && c.bytes().all(|b| matches!(b, b'-' | b':' | b' '))
            })
    }
}

pub(crate) fn parse_md_first_cell(row: &str) -> Option<String> {
    let (mut chars, mut cell) = (row.trim().strip_prefix('|')?.chars(), String::new());
    while let Some(ch) = chars.next() {
        match ch {
            '\\' => {
                if let Some(n) = chars.next() {
                    cell.push(n);
                }
            }
            '|' => break,
            _ => cell.push(ch),
        }
    }
    Some(cell.trim().to_owned())
}

pub(crate) struct MdTableRow<'a> {
    pub(crate) line: usize,
    pub(crate) raw: &'a str,
}

pub(crate) struct MdTable<'a> {
    pub(crate) rows: Vec<MdTableRow<'a>>,
}

pub(crate) fn parse_md_tables(md: &str) -> Vec<MdTable<'_>> {
    let lines: Vec<&str> = md.lines().collect();
    let (mut tables, mut fence, mut idx) = (Vec::new(), MarkdownFence::default(), 0usize);
    while let Some(&raw) = lines.get(idx) {
        let t = raw.trim();
        if fence.update(t) || fence.is_open() {
            idx += 1;
            continue;
        }
        if is_md_table_row(t) && lines.get(idx + 1).is_some_and(|n| is_md_table_separator(n.trim())) {
            let mut rows = Vec::new();
            idx += 2;
            while let Some(&row_raw) = lines.get(idx) {
                let rt = row_raw.trim();
                // CB-1997: Do not toggle `fence` here; leave fence lines for the outer loop so a
                // fence immediately following a table is not processed twice.
                if !is_md_table_row(rt) {
                    break;
                }
                rows.push(MdTableRow { line: idx + 1, raw: rt });
                idx += 1;
            }
            tables.push(MdTable { rows });
            continue;
        }
        idx += 1;
    }
    tables
}

pub(crate) fn path_contains_dir(t: &str, dir: &str) -> bool {
    t == dir || t.starts_with(&format!("{dir}/")) || t.contains(&format!("/{dir}/")) || t.ends_with(&format!("/{dir}"))
}
pub(crate) fn archive_leaf_name(display_path: &str) -> &str {
    display_path.rsplit(['/', '\\', '!']).next().unwrap_or(display_path)
}
pub(crate) fn ensure_non_symlink_regular_file(path: &Path, label: &str) -> Result<std::fs::Metadata, String> {
    let meta = std::fs::symlink_metadata(path).map_err(|e| format!("stat `{label}`: {e}"))?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return Err(format!("`{label}`: must be a regular non-symlink file"));
    }
    Ok(meta)
}
pub(crate) fn read_non_symlink_regular_bytes(path: &Path, max_bytes: usize, label: &str) -> Result<Vec<u8>, String> {
    let meta = ensure_non_symlink_regular_file(path, label)?;
    if meta.len() > u64::try_from(max_bytes).unwrap_or(u64::MAX) {
        return Err(format!("`{label}`: size {} exceeds bounded scan limit {max_bytes} bytes", meta.len()));
    }
    curvebook_platform::fs::read_regular_file_bytes(path, max_bytes).map_err(|e| format!("read `{label}`: {e}"))
}
pub(crate) fn is_regular_file(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_file())
}
pub(crate) fn is_real_dir(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_dir())
}
pub(crate) fn read_dir_paths_sorted(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(dir)
        .map_err(|e| format!("read_dir {}: {e}", dir.display()))?
        .map(|entry| entry.map(|e| e.path()).map_err(|e| format!("dir entry under {}: {e}", dir.display())))
        .collect::<Result<_, _>>()?;
    paths.sort();
    Ok(paths)
}
pub fn rel_slash(root: &Path, path: &Path) -> Result<String, String> {
    Ok(path.strip_prefix(root).map_err(|e| format!("strip prefix {}: {e}", path.display()))?.to_string_lossy().replace('\\', "/"))
}
pub(crate) fn rel_slash_lossy(root: &Path, path: &Path) -> String {
    path.strip_prefix(root).unwrap_or(path).to_string_lossy().replace('\\', "/")
}
pub fn lower_ext(path: &str) -> String {
    Path::new(path).extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).unwrap_or_default()
}
pub(crate) fn has_ext_ci(path: &Path, exts: &[&str]) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|ext| exts.iter().any(|c| ext.eq_ignore_ascii_case(c)))
}
fn looks_like_zip(bytes: &[u8]) -> bool {
    bytes.starts_with(b"PK\x03\x04") || bytes.starts_with(b"PK\x05\x06") || bytes.starts_with(b"PK\x07\x08") || crate::zip_read::has_zip_eocd(bytes)
}
pub(crate) fn is_zip_container(path: &str, bytes: &[u8], extra_exts: &[&str]) -> bool {
    has_ext_ci(Path::new(path), ZIP_CONTAINER_EXTS) || (!extra_exts.is_empty() && has_ext_ci(Path::new(path), extra_exts)) || looks_like_zip(bytes)
}

pub(crate) enum ZipOpenError {
    MaxDepth,
    Invalid(String),
}

pub(crate) fn open_zip_at_depth(bytes: &[u8], depth: usize) -> Result<crate::zip_read::ZipArchive, ZipOpenError> {
    if depth >= MAX_ARCHIVE_DEPTH {
        return Err(ZipOpenError::MaxDepth);
    }
    crate::zip_read::ZipArchive::from_bytes_with_limits(bytes, crate::zip_read::ZipLimits::default()).map_err(ZipOpenError::Invalid)
}

pub(crate) fn visit_zip_comments(display_path: &str, zip: &crate::zip_read::ZipArchive, mut on_comment: impl FnMut(&str, &[u8])) {
    if !zip.archive_comment().is_empty() {
        on_comment(&format!("{display_path}#comment"), zip.archive_comment());
    }
    for (name, comment) in zip.entry_comments() {
        on_comment(&format!("{display_path}!{name}#comment"), comment);
    }
}

pub(crate) fn walk_tree_entries(dir: &Path, on_entry: &mut impl FnMut(&Path, &std::fs::Metadata) -> Result<bool, String>) -> Result<(), String> {
    for path in read_dir_paths_sorted(dir)? {
        let meta = std::fs::symlink_metadata(&path).map_err(|e| format!("stat {}: {e}", path.display()))?;
        if on_entry(&path, &meta)? {
            walk_tree_entries(&path, on_entry)?;
        }
    }
    Ok(())
}

pub(crate) fn walk_file_paths(
    dir: &Path,
    skip_dir: &impl Fn(&Path) -> bool,
    keep_file: &impl Fn(&Path) -> bool,
    out: &mut Vec<PathBuf>,
) -> Result<(), String> {
    walk_tree_entries(dir, &mut |path, meta| {
        if meta.file_type().is_symlink() {
            return Ok(false);
        }
        if meta.is_dir() {
            return Ok(!skip_dir(path));
        }
        if meta.is_file() && keep_file(path) {
            out.push(path.to_path_buf());
        }
        Ok(false)
    })
}

pub(crate) fn walk_rel_files(
    root: &Path,
    dir: &Path,
    skip_dir: &impl Fn(&Path) -> bool,
    keep_file: &impl Fn(&Path) -> bool,
    out: &mut Vec<String>,
) -> Result<(), String> {
    let mut paths = Vec::new();
    walk_file_paths(dir, skip_dir, keep_file, &mut paths)?;
    for path in paths {
        out.push(rel_slash(root, &path)?);
    }
    Ok(())
}

pub(crate) fn collect_dist_files(root: &Path, dir: &Path, out: &mut Vec<String>) -> Result<(), String> {
    walk_rel_files(root, dir, &|_| false, &|_| true, out)
}

pub(crate) fn walk_dist_entries(dist_dir: &Path, mut on_entry: impl FnMut(&str, &Path) -> Result<(), String>) -> Result<usize, String> {
    if !dist_dir.exists() {
        return Err(format!("dist directory `{}` does not exist", dist_dir.display()));
    }
    let mut rel_files = Vec::new();
    collect_dist_files(dist_dir, dist_dir, &mut rel_files)?;
    rel_files.sort();
    for rel in &rel_files {
        on_entry(rel, &dist_dir.join(rel))?;
    }
    Ok(rel_files.len())
}

pub(crate) fn run_repo_and_dist_gate<T: Display>(
    root: &Path,
    scan_repo: impl FnOnce(&Path, &[String]) -> Result<Vec<T>, String>,
    scan_dist: impl FnOnce(&Path) -> Result<(DistScanStats, Vec<T>), String>,
    ok_prefix: &str,
    err_heading: &str,
) -> Result<(), String> {
    let files = crate::repo_files(root)?;
    let mut hits = scan_repo(root, &files)?;
    let dist_dir = root.join("dist");
    let dist_stats = dist_dir.exists().then(|| scan_dist(&dist_dir)).transpose()?.map(|(stats, dist_hits)| {
        hits.extend(dist_hits);
        stats
    });
    report_gate_result(
        || match dist_stats {
            Some(s) => {
                format!("{ok_prefix} across {} tracked files and {} dist/ files ({} archive entries)", files.len(), s.files, s.archive_entries)
            }
            None => format!("{ok_prefix} across {} tracked files", files.len()),
        },
        err_heading,
        &hits,
    )
}

#[cfg_attr(not(feature = "docs-site"), allow(dead_code))]
pub(crate) fn collect_files_no_symlinks(root: &Path, dir: &Path, symlink_msg: &str, out: &mut Vec<String>) -> Result<(), String> {
    walk_tree_entries(dir, &mut |path, meta| {
        if meta.file_type().is_symlink() {
            return Err(format!("{}: {symlink_msg}", path.display()));
        }
        if meta.is_file() {
            out.push(rel_slash(root, path)?);
        }
        Ok(meta.is_dir())
    })
}

static SCRATCH_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub(crate) struct ScratchDir(PathBuf);

impl ScratchDir {
    pub(crate) fn new(prefix: &str, label: &str) -> Result<Self, String> {
        Self::new_in(&std::env::temp_dir(), prefix, label)
    }

    pub(crate) fn new_in(parent: &Path, prefix: &str, label: &str) -> Result<Self, String> {
        let seq = SCRATCH_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        let path = parent.join(format!("{prefix}-{label}-{}-{nanos}-{seq}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).map_err(|e| format!("create scratch dir {}: {e}", path.display()))?;
        Ok(Self(path))
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

#[cfg_attr(not(feature = "docs-site"), allow(dead_code))]
pub(crate) fn workspace_version_or_pkg(root: &Path) -> String {
    crate::version::read_workspace_version_from_root(root).unwrap_or_else(|_| String::from(env!("CARGO_PKG_VERSION")))
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        make_tree_writable_best_effort(&self.0);
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(unix)]
fn make_tree_writable_best_effort(dir: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let Ok(meta) = std::fs::symlink_metadata(dir) else { return };
    if meta.file_type().is_symlink() {
        return;
    }
    let mut perms = meta.permissions();
    perms.set_mode(perms.mode() | if meta.is_dir() { 0o700 } else { 0o600 });
    let _ = std::fs::set_permissions(dir, perms);
    if meta.is_dir()
        && let Ok(entries) = std::fs::read_dir(dir)
    {
        entries.flatten().for_each(|e| make_tree_writable_best_effort(&e.path()));
    }
}

#[cfg(not(unix))]
fn make_tree_writable_best_effort(_dir: &Path) {}

pub(crate) fn normalize_newlines(s: &str) -> String {
    s.replace("\r\n", "\n")
}

/// Verify (when `check` is `true`) or atomically write a generated text file.
/// `label` names the `cargo xtask <label>` subcommand that regenerates the file.
pub(crate) fn sync_generated_file(path: &Path, expected: &str, check: bool, label: &str) -> Result<(), String> {
    if check {
        let existing =
            std::fs::read_to_string(path).map_err(|e| format!("{label}: `{}` could not be read ({e}); run `cargo xtask {label}`", path.display()))?;
        if normalize_newlines(&existing) != normalize_newlines(expected) {
            return Err(format!("{label}: `{}` is out of sync; run `cargo xtask {label}`", path.display()));
        }
        return Ok(());
    }
    curvebook_platform::write_atomic(path, expected.as_bytes()).map_err(|e| format!("{label}: write {}: {e}", path.display()))
}
pub(crate) fn unquote_scalar(raw: &str) -> &str {
    let t = raw.trim();
    t.strip_prefix('"').and_then(|s| s.strip_suffix('"')).or_else(|| t.strip_prefix('\'').and_then(|s| s.strip_suffix('\''))).unwrap_or(t)
}

pub(crate) fn strip_hash_comment(line: &str, require_ws_before_hash: bool) -> &str {
    let (bytes, mut quote, mut esc) = (line.as_bytes(), 0u8, false);
    for (i, &b) in bytes.iter().enumerate() {
        if quote == b'"' {
            if esc {
                esc = false;
            } else if b == b'\\' {
                esc = true;
            } else if b == b'"' {
                quote = 0;
            }
        } else if quote == b'\'' {
            if b == b'\'' {
                quote = 0;
            }
        } else if matches!(b, b'"' | b'\'') {
            quote = b;
        } else if b == b'#' && (!require_ws_before_hash || i.checked_sub(1).and_then(|k| bytes.get(k)).is_none_or(u8::is_ascii_whitespace)) {
            return line.get(..i).unwrap_or(line);
        }
    }
    line
}
pub(crate) fn strip_toml_comment(line: &str) -> &str {
    strip_hash_comment(line, false)
}

pub(crate) fn next_ident_pattern_match<'a>(line: &str, from: usize, patterns: &[&'a str]) -> Option<(usize, &'a str)> {
    let (bytes, mut best) = (line.as_bytes(), None::<(usize, &'a str)>);
    for &pat in patterns {
        let mut search = from;
        while let Some(rel) = line.get(search..).and_then(|s| s.find(pat)) {
            let (pos, end) = (search + rel, search + rel + pat.len());
            if pos.checked_sub(1).and_then(|k| bytes.get(k)).is_none_or(|&b| !is_ident_byte(b)) && bytes.get(end).is_none_or(|&b| !is_ident_byte(b)) {
                if best.is_none_or(|(bp, bpat)| pos < bp || (pos == bp && pat.len() > bpat.len())) {
                    best = Some((pos, pat));
                }
                break;
            }
            search = pos + line.get(pos..).and_then(|s| s.chars().next()).map_or(1, char::len_utf8);
        }
    }
    best
}

pub(crate) fn format_error_list<T: Display>(heading: &str, items: &[T]) -> String {
    let rendered: Vec<String> = items.iter().map(ToString::to_string).collect();
    format!("{} {heading}:\n  {}", items.len(), rendered.join("\n  "))
}

// ---------- Shared HTML5 tag/comment/attribute scanning ----------

pub(crate) fn find_html_comment_end(after_open: &str) -> Option<usize> {
    let mut s = 0u8;
    for (i, &b) in after_open.as_bytes().iter().enumerate() {
        s = match (s, b) {
            (0 | 1 | 4 | 5, b'>') => return Some(i + 1),
            (0, b'-') => 1,
            (1 | 3 | 4, b'-') => 4,
            (2 | 5, b'-') => 3,
            (4, b'!') => 5,
            _ => 2,
        };
    }
    None
}

#[must_use]
fn is_html_tag_start(after_lt: &str) -> bool {
    matches!(after_lt.as_bytes().first(), Some(b'a'..=b'z' | b'A'..=b'Z' | b'/' | b'!' | b'?'))
}

#[must_use]
pub(crate) fn find_html_raw_close_tag_start(html: &str, body_start: usize, tag_lower: &str) -> Option<usize> {
    let (b, t) = (html.as_bytes(), tag_lower.as_bytes());
    // CB-1145: a body shorter than `</tag` has no close tag; never index past the end.
    (body_start..=b.len().checked_sub(2 + t.len())?).find(|&i| {
        b.get(i..i + 2 + t.len()).and_then(|w| w.strip_prefix(b"</")).is_some_and(|rest| rest.eq_ignore_ascii_case(t))
            && matches!(b.get(i + 2 + t.len()), Some(b'>' | b'/' | b' ' | b'\t' | b'\r' | b'\n' | b'\x0c'))
    })
}

fn skip_html_raw_or_rcdata_element(html: &str, body_start: usize, tag_lower: &str) -> Result<(usize, usize), String> {
    let body_end = find_html_raw_close_tag_start(html, body_start, tag_lower).ok_or_else(|| format!("unclosed `<{tag_lower}>` element"))?;
    let close_gt = html.get(body_end + 1..).and_then(find_html_tag_close).ok_or_else(|| format!("unclosed `</{tag_lower}>` closing tag"))?;
    Ok((body_end, body_end + close_gt + 2))
}

pub(crate) fn find_html_tag_close(rest: &str) -> Option<usize> {
    let bytes = rest.as_bytes();
    if matches!(bytes.first(), Some(b'!' | b'?')) || (bytes.first() == Some(&b'/') && !bytes.get(1).is_some_and(u8::is_ascii_alphabetic)) {
        return rest.find('>');
    }
    let (mut s, mut i) = (0u8, usize::from(bytes.first() == Some(&b'/')));
    while let Some(&ch) = bytes.get(i) {
        s = match (s, ch) {
            (5, b'"') | (6, b'\'') => 1,
            (5 | 6, _) => s,
            (_, b'>') => return Some(i),
            (4, b'"') => 5,
            (4, b'\'') => 6,
            (4, c) if c.is_ascii_whitespace() => 4,
            (4, _) => 7,
            (7, c) if c.is_ascii_whitespace() => 1,
            (7, _) => 7,
            (2 | 3, b'=') => 4,
            (0..=3, b'/') => 1,
            (2, c) if c.is_ascii_whitespace() => 3,
            (0, c) if c.is_ascii_whitespace() => 1,
            (1 | 3, c) if c.is_ascii_whitespace() => s,
            (1 | 3, _) => 2,
            _ => s,
        };
        i += 1;
    }
    None
}

#[must_use]
pub(crate) fn extract_html_tag_name(trimmed_tag: &str) -> &str {
    let body = trimmed_tag.strip_prefix('/').unwrap_or(trimmed_tag).trim_start();
    body.get(..body.bytes().position(|b| b.is_ascii_whitespace() || b == b'/').unwrap_or(body.len())).unwrap_or("")
}

pub(crate) fn parse_html_tag_attributes(tag_body: &str) -> Vec<(String, String)> {
    let (b, mut attrs) = (tag_body.as_bytes(), Vec::new());
    let skip = |i: &mut usize, pred: fn(&u8) -> bool| {
        while b.get(*i).is_some_and(pred) {
            *i += 1;
        }
    };
    let mut i = b.iter().position(|c| c.is_ascii_whitespace() || *c == b'/').unwrap_or(b.len());
    while i < b.len() {
        skip(&mut i, |c| c.is_ascii_whitespace() || *c == b'/');
        if i >= b.len() {
            break;
        }
        let ks = i;
        i += 1;
        skip(&mut i, |c| !c.is_ascii_whitespace() && !matches!(c, b'=' | b'/'));
        let key = tag_body.get(ks..i).unwrap_or("");
        skip(&mut i, u8::is_ascii_whitespace);
        if b.get(i) != Some(&b'=') {
            if !key.is_empty() {
                attrs.push((key.to_owned(), String::new()));
            }
            continue;
        }
        i += 1;
        skip(&mut i, u8::is_ascii_whitespace);
        let (vs, ve) = if let Some(&q) = b.get(i).filter(|&&c| matches!(c, b'"' | b'\'')) {
            let vs = i + 1;
            i = vs;
            while b.get(i).is_some_and(|&c| c != q) {
                i += 1;
            }
            let ve = i;
            i = (i + 1).min(b.len());
            (vs, ve)
        } else {
            let s = i;
            skip(&mut i, |c| !c.is_ascii_whitespace());
            (s, i)
        };
        attrs.push((key.to_owned(), unescape_html_attr(tag_body.get(vs..ve).unwrap_or(""))));
    }
    attrs
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HtmlWalkMode {
    Strict,
    Lenient,
}

#[allow(dead_code)]
pub(crate) enum HtmlEvent<'a> {
    Text { start: usize, text: &'a str },
    Comment { start: usize, body: &'a str },
    Cdata { start: usize, body: &'a str },
    Tag { start: usize, end: usize, trimmed: &'a str, tag_lower: &'a str, is_close: bool, self_closing: bool },
    RawText { start: usize, tag_lower: &'a str, body: &'a str },
}

pub(crate) fn walk_html_events(
    html: &str,
    mode: HtmlWalkMode,
    raw_tags: &[&str],
    mut on_event: impl FnMut(HtmlEvent<'_>) -> Result<std::ops::ControlFlow<()>, String>,
) -> Result<(), String> {
    let mut off = 0usize;
    while let Some(rel_lt) = html.get(off..).and_then(|r| r.find('<')) {
        let tag_abs = off + rel_lt;
        if let Some(before) = html.get(off..tag_abs).filter(|s| !s.is_empty())
            && on_event(HtmlEvent::Text { start: off, text: before })?.is_break()
        {
            return Ok(());
        }
        let Some(after_lt) = html.get(tag_abs + 1..) else {
            off = html.len();
            break;
        };
        if !is_html_tag_start(after_lt) {
            if on_event(HtmlEvent::Text { start: tag_abs, text: "<" })?.is_break() {
                return Ok(());
            }
            off = tag_abs + 1;
            continue;
        }
        if let Some(after_c) = after_lt.strip_prefix("!--") {
            let (body, end_off) = match find_html_comment_end(after_c) {
                Some(end_rel) => (after_c.get(..end_rel).unwrap_or(after_c).trim_end_matches("-->"), tag_abs + 4 + end_rel),
                None if mode == HtmlWalkMode::Strict => return Err(String::from("unclosed HTML comment `<!--`")),
                None => (after_c.trim_end_matches("-->"), html.len()),
            };
            if on_event(HtmlEvent::Comment { start: tag_abs, body })?.is_break() {
                return Ok(());
            }
            off = end_off;
            continue;
        }
        if let Some(after_cdata) = after_lt.strip_prefix("![CDATA[") {
            let (body, end_off) = match after_cdata.find("]]>") {
                Some(rel) => (after_cdata.get(..rel).unwrap_or(""), tag_abs + 12 + rel),
                None if mode == HtmlWalkMode::Strict => return Err(String::from("unclosed `<![CDATA[` section")),
                None => (after_cdata, html.len()),
            };
            if on_event(HtmlEvent::Cdata { start: tag_abs, body })?.is_break() {
                return Ok(());
            }
            off = end_off;
            continue;
        }
        let Some(tag_end) = find_html_tag_close(after_lt) else {
            if mode == HtmlWalkMode::Strict {
                return Err(String::from("unclosed HTML tag or attribute quote"));
            }
            if on_event(HtmlEvent::Text { start: tag_abs, text: "<" })?.is_break() {
                return Ok(());
            }
            off = tag_abs + 1;
            continue;
        };
        let (after_tag, trimmed) = ((tag_abs + 2 + tag_end).min(html.len()), after_lt.get(..tag_end).unwrap_or("").trim());
        let (is_close, tag_lower) = (trimmed.starts_with('/'), extract_html_tag_name(trimmed).to_ascii_lowercase());
        let self_closing = !is_close && trimmed.ends_with('/');
        if on_event(HtmlEvent::Tag { start: tag_abs, end: after_tag, trimmed, tag_lower: &tag_lower, is_close, self_closing })?.is_break() {
            return Ok(());
        }
        off = after_tag;
        if !is_close && !self_closing && raw_tags.contains(&tag_lower.as_str()) {
            let rest = html.get(off..).unwrap_or("");
            let (body_end, after_close) = match skip_html_raw_or_rcdata_element(rest, 0, &tag_lower) {
                Ok(pair) => pair,
                Err(e) if mode == HtmlWalkMode::Strict => return Err(e),
                Err(_) => (rest.len(), rest.len()),
            };
            if on_event(HtmlEvent::RawText { start: off, tag_lower: &tag_lower, body: rest.get(..body_end).unwrap_or("") })?.is_break() {
                return Ok(());
            }
            off += after_close;
        }
    }
    if let Some(tail) = html.get(off..).filter(|s| !s.is_empty()) {
        let _ = on_event(HtmlEvent::Text { start: off, text: tail })?;
    }
    Ok(())
}

pub(crate) fn walk_html_open_tags(html: &str, mut on_tag: impl FnMut(&str, &str) -> Result<(), String>) -> Result<(), String> {
    walk_html_events(html, HtmlWalkMode::Strict, &["title", "textarea", "script", "style"], |ev| {
        if let HtmlEvent::Tag { trimmed, tag_lower, is_close: false, .. } = ev {
            on_tag(tag_lower, trimmed)?;
        }
        Ok(std::ops::ControlFlow::Continue(()))
    })
}

// ---------- Compact TOML entry scanner (Cargo.toml / deny.toml) ----------

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TomlVal {
    Str(String),
    Array(Vec<TomlVal>),
    InlineTable(Vec<(Vec<String>, TomlVal)>),
    Other(String),
}

impl TomlVal {
    pub(crate) fn as_str(&self) -> Option<&str> {
        if let Self::Str(s) = self { Some(s) } else { None }
    }
    pub(crate) fn collect_strings<'a>(&'a self, out: &mut Vec<&'a str>) {
        match self {
            Self::Str(s) => out.push(s),
            Self::Array(items) => items.iter().for_each(|v| v.collect_strings(out)),
            Self::InlineTable(pairs) => pairs.iter().for_each(|(_, v)| v.collect_strings(out)),
            Self::Other(_) => {}
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TomlEntry {
    Section { line: usize, path: Vec<String> },
    Leaf { line: usize, path: Vec<String>, value: TomlVal },
}

pub(crate) fn parse_toml_entries(src: &str) -> Vec<TomlEntry> {
    use toml_parser::Source;
    use toml_parser::decoder::ScalarKind;
    use toml_parser::parser::{Event, EventKind, parse_document};

    let source = Source::new(src);
    let tokens: Vec<_> = source.lex().collect();
    let mut events: Vec<Event> = Vec::new();
    let mut errors = Vec::new();
    parse_document(&tokens, &mut events, &mut errors);

    let line_starts = line_starts(src);

    let decode_key = |ev: &Event| -> Option<String> {
        let raw = source.get(*ev)?;
        let mut out = std::borrow::Cow::Borrowed("");
        let mut errs = Vec::new();
        raw.decode_key(&mut out, &mut errs);
        Some(out.into_owned())
    };
    let decode_scalar = |ev: &Event| -> TomlVal {
        let Some(raw) = source.get(*ev) else {
            return TomlVal::Other(String::new());
        };
        let mut out = std::borrow::Cow::Borrowed("");
        let mut errs = Vec::new();
        let kind = raw.decode_scalar(&mut out, &mut errs);
        if kind == ScalarKind::String { TomlVal::Str(out.into_owned()) } else { TomlVal::Other(out.trim().to_owned()) }
    };

    enum Container {
        Array(Vec<TomlVal>),
        InlineTable { pairs: Vec<(Vec<String>, TomlVal)>, cur_key: Vec<String> },
    }

    let (mut out, mut cur_sec, mut cur_key, mut key_line) = (Vec::new(), Vec::<String>::new(), Vec::<String>::new(), 1usize);
    let (mut in_header, mut header_line, mut header_key) = (false, 1usize, Vec::<String>::new());
    let mut stack: Vec<Container> = Vec::new();

    let push_val =
        |val: TomlVal, stack: &mut Vec<Container>, cur_sec: &[String], cur_key: &mut Vec<String>, key_line: usize, out: &mut Vec<TomlEntry>| {
            if let Some(top) = stack.last_mut() {
                match top {
                    Container::Array(items) => items.push(val),
                    Container::InlineTable { pairs, cur_key: ikey } => {
                        if !ikey.is_empty() {
                            pairs.push((std::mem::take(ikey), val));
                        }
                    }
                }
            } else if !cur_key.is_empty() {
                let mut full = cur_sec.to_vec();
                full.append(cur_key);
                flatten_toml_leaf(key_line, &full, val, out);
            }
        };

    for ev in &events {
        match ev.kind() {
            EventKind::StdTableOpen | EventKind::ArrayTableOpen => {
                in_header = true;
                header_line = line_of(&line_starts, ev.span().start());
                header_key.clear();
            }
            EventKind::StdTableClose | EventKind::ArrayTableClose => {
                in_header = false;
                cur_sec = std::mem::take(&mut header_key);
                if !cur_sec.is_empty() {
                    out.push(TomlEntry::Section { line: header_line, path: cur_sec.clone() });
                }
            }
            EventKind::SimpleKey => {
                let Some(seg) = decode_key(ev) else { continue };
                if in_header {
                    header_key.push(seg);
                } else if let Some(Container::InlineTable { cur_key: ikey, .. }) = stack.last_mut() {
                    ikey.push(seg);
                } else {
                    if cur_key.is_empty() {
                        key_line = line_of(&line_starts, ev.span().start());
                    }
                    cur_key.push(seg);
                }
            }
            EventKind::ArrayOpen => stack.push(Container::Array(Vec::new())),
            EventKind::ArrayClose => {
                if let Some(Container::Array(items)) = stack.pop() {
                    push_val(TomlVal::Array(items), &mut stack, &cur_sec, &mut cur_key, key_line, &mut out);
                }
            }
            EventKind::InlineTableOpen => stack.push(Container::InlineTable { pairs: Vec::new(), cur_key: Vec::new() }),
            EventKind::InlineTableClose => {
                if let Some(Container::InlineTable { pairs, .. }) = stack.pop() {
                    push_val(TomlVal::InlineTable(pairs), &mut stack, &cur_sec, &mut cur_key, key_line, &mut out);
                }
            }
            EventKind::Scalar => {
                let val = decode_scalar(ev);
                push_val(val, &mut stack, &cur_sec, &mut cur_key, key_line, &mut out);
            }
            EventKind::KeySep
            | EventKind::KeyValSep
            | EventKind::ValueSep
            | EventKind::Whitespace
            | EventKind::Comment
            | EventKind::Newline
            | EventKind::Error => {}
        }
    }
    out
}

pub(crate) fn line_starts(src: &str) -> Vec<usize> {
    let mut starts = vec![0usize];
    for (idx, b) in src.bytes().enumerate() {
        if b == b'\n' {
            starts.push(idx + 1);
        }
    }
    starts
}

pub(crate) fn line_of(line_starts: &[usize], offset: usize) -> usize {
    line_starts.partition_point(|&start| start <= offset).max(1)
}

fn flatten_toml_leaf(line: usize, prefix: &[String], val: TomlVal, out: &mut Vec<TomlEntry>) {
    match val {
        TomlVal::InlineTable(pairs) if !pairs.is_empty() => {
            for (sub, v) in pairs {
                let mut next = prefix.to_vec();
                next.extend(sub);
                flatten_toml_leaf(line, &next, v, out);
            }
        }
        TomlVal::InlineTable(_) => out.push(TomlEntry::Leaf { line, path: prefix.to_vec(), value: TomlVal::Other(String::new()) }),
        other => out.push(TomlEntry::Leaf { line, path: prefix.to_vec(), value: other }),
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use std::path::{Path, PathBuf};
    use std::process::Command;

    use super::ScratchDir;

    pub(crate) struct TestDir {
        inner: ScratchDir,
    }

    impl TestDir {
        pub(crate) fn new(label: &str) -> Self {
            Self { inner: ScratchDir::new("cb-xtask", label).unwrap() }
        }
        pub(crate) fn git_repo(label: &str) -> Self {
            let dir = Self::new(label);
            for args in [&["init", "-q"][..], &["config", "user.name", "Test"], &["config", "user.email", "test@example.com"]] {
                dir.run_git(args);
            }
            dir
        }
        pub(crate) fn path(&self) -> &Path {
            self.inner.path()
        }
        pub(crate) fn join(&self, rel: impl AsRef<Path>) -> PathBuf {
            self.path().join(rel)
        }
        pub(crate) fn write(&self, rel: &str, content: &str) -> PathBuf {
            self.write_bytes(rel, content.as_bytes())
        }
        pub(crate) fn write_bytes(&self, rel: &str, bytes: &[u8]) -> PathBuf {
            let full = self.path().join(rel);
            if let Some(parent) = full.parent() {
                std::fs::create_dir_all(parent).unwrap();
            }
            std::fs::write(&full, bytes).unwrap();
            full
        }
        pub(crate) fn run_git(&self, args: &[&str]) {
            let out = Command::new("git").current_dir(self.path()).args(args).output().unwrap();
            assert!(out.status.success(), "git {:?} failed: {}", args, String::from_utf8_lossy(&out.stderr));
        }
        pub(crate) fn git_add_all(&self) {
            self.run_git(&["add", "-A"]);
        }
    }

    impl AsRef<Path> for TestDir {
        fn as_ref(&self) -> &Path {
            self.path()
        }
    }

    pub(crate) fn zip_bytes(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut zw = crate::zip_read::TestZipWriter::new();
        for &(name, body) in entries {
            zw.add_file(name, body.to_vec()).unwrap();
        }
        zw.finish().unwrap()
    }

    pub(crate) fn to_utf16_bytes(text: &str, little_endian: bool, include_bom: bool) -> Vec<u8> {
        let mut out = Vec::with_capacity(text.len() * 2 + 2);
        if include_bom {
            out.extend_from_slice(if little_endian { &[0xFF, 0xFE] } else { &[0xFE, 0xFF] });
        }
        for u in text.encode_utf16() {
            out.extend_from_slice(&if little_endian { u.to_le_bytes() } else { u.to_be_bytes() });
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::parse_md_tables;

    #[test]
    fn cb_1997_code_fence_immediately_after_table_preserves_subsequent_tables() {
        for fence in ["```", "~~~"] {
            let md = format!(
                "| A | B |\n|---|---|\n| r1 | v1 |\n{fence}markdown\n| Fake | Ignored |\n|---|---|\n| nope | nope |\n{fence}\n\n| C | D |\n|---|---|\n| r2 | v2 |\n"
            );
            let tables = parse_md_tables(&md);
            assert_eq!(tables.len(), 2, "fence `{fence}` immediately after table must not hide later tables");
            assert_eq!(tables[0].rows.len(), 1);
            assert_eq!(tables[0].rows[0].raw, "| r1 | v1 |");
            assert_eq!(tables[1].rows.len(), 1);
            assert_eq!(tables[1].rows[0].raw, "| r2 | v2 |");
        }
    }
}
