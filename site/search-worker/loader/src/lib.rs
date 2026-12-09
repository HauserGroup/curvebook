//! Search loader for `search.curvebook.org`.
//!
//! Reads a staged CurveBook website (the `pages-stage` output) and writes:
//! - `sections.json`: every searchable section, for `worker/build-index.mjs`;
//! - `shell.html`: the results-page template, built from `404.html`.
//!
//! The HTML it relies on is documented in `site/search-worker/README.md`. Anything missing from
//! that contract is a hard error, so a template change fails the search check instead of
//! publishing a broken index.
#![forbid(unsafe_code)]
#![deny(clippy::indexing_slicing)]

pub mod entities;
pub mod extract;
pub mod html;
pub mod shell;

use std::fmt;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use extract::{Section, extract_az, extract_page};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoaderError {
    Io { path: String, detail: String },
    Html { page: String, offset: usize, detail: &'static str },
    Contract { page: String, detail: String },
    Json(String),
}

impl fmt::Display for LoaderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, detail } => write!(f, "{path}: {detail}"),
            Self::Html { page, offset, detail } => write!(f, "{page}: {detail} at byte {offset}"),
            Self::Contract { page, detail } => write!(f, "{page}: {detail} (see site/search-worker/README.md)"),
            Self::Json(detail) => write!(f, "sections.json: {detail}"),
        }
    }
}

impl std::error::Error for LoaderError {}

fn io_error(path: &Path, e: &std::io::Error) -> LoaderError {
    LoaderError::Io { path: path.display().to_string(), detail: e.to_string() }
}

/// Manual directory whose pages are indexed.
pub const MANUAL_DIR: &str = "manual/latest";
/// The A–Z index page, indexed one entry at a time.
pub const AZ_PAGE: &str = "manual/latest/az-index.html";
/// The page the results shell is built from.
pub const SHELL_SOURCE: &str = "404.html";

/// Whether the staged page `rel` (forward slashes) is indexed as full text.
///
/// Skipped: generated registry tables (covered by A–Z entries), the A–Z page itself, section hub
/// pages and other link lists, the 404 page, and `compare.html` (which carries scoped comparative
/// product names excluded from search output per `docs/clean-room.md`).
pub fn is_indexed_page(rel: &str) -> bool {
    let Some(name) = rel.rsplit('/').next() else { return false };
    if !name.ends_with(".html") {
        return false;
    }
    if let Some(manual) = rel.strip_prefix("manual/latest/") {
        return !manual.starts_with("registry/")
            && !name.starts_with("section-")
            && !matches!(name, "index.html" | "az-index.html" | "reference.html" | "support.html");
    }
    !rel.contains('/') && !matches!(name, "404.html" | "compare.html")
}

/// Maximum size of a single staged HTML file read by the loader (16 MiB).
pub const MAX_HTML_BYTES: u64 = 16 * 1024 * 1024;

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

fn read(path: &Path) -> Result<String, LoaderError> {
    let meta = fs::symlink_metadata(path).map_err(|e| io_error(path, &e))?;
    if meta.file_type().is_symlink() {
        return Err(LoaderError::Io {
            path: path.display().to_string(),
            detail: String::from("refusing to read symlink"),
        });
    }
    if !meta.file_type().is_file() {
        return Err(LoaderError::Io {
            path: path.display().to_string(),
            detail: String::from("not a regular file"),
        });
    }
    if meta.len() > MAX_HTML_BYTES {
        return Err(LoaderError::Io {
            path: path.display().to_string(),
            detail: format!("file exceeds {MAX_HTML_BYTES}-byte limit"),
        });
    }
    let file = fs::File::open(path).map_err(|e| io_error(path, &e))?;
    let mut buf = Vec::new();
    file.take(MAX_HTML_BYTES + 1).read_to_end(&mut buf).map_err(|e| io_error(path, &e))?;
    if (buf.len() as u64) > MAX_HTML_BYTES {
        return Err(LoaderError::Io {
            path: path.display().to_string(),
            detail: format!("file exceeds {MAX_HTML_BYTES}-byte limit"),
        });
    }
    String::from_utf8(buf).map_err(|e| LoaderError::Io { path: path.display().to_string(), detail: e.to_string() })
}

fn read_dir_sorted(dir: &Path) -> Result<Vec<PathBuf>, LoaderError> {
    let mut entries = Vec::new();
    for entry in fs::read_dir(dir).map_err(|e| io_error(dir, &e))? {
        entries.push(entry.map_err(|e| io_error(dir, &e))?.path());
    }
    entries.sort();
    Ok(entries)
}

fn collect_html(root: &Path, dir: &Path, out: &mut Vec<String>) -> Result<(), LoaderError> {
    for path in read_dir_sorted(dir)? {
        let meta = fs::symlink_metadata(&path).map_err(|e| io_error(&path, &e))?;
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            collect_html(root, &path, out)?;
        } else if meta.is_file()
            && let Ok(rel) = path.strip_prefix(root)
        {
            let rel = rel.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/");
            if is_indexed_page(&rel) {
                out.push(rel);
            }
        }
    }
    Ok(())
}

/// The staged pages that are indexed, sorted: root landing pages, then the manual.
pub fn indexed_pages(site: &Path) -> Result<Vec<String>, LoaderError> {
    let mut pages = Vec::new();
    for path in read_dir_sorted(site)? {
        let meta = fs::symlink_metadata(&path).map_err(|e| io_error(&path, &e))?;
        if meta.file_type().is_file()
            && let Some(name) = path.file_name().and_then(|n| n.to_str())
            && is_indexed_page(name)
        {
            pages.push(name.to_owned());
        }
    }
    let manual = site.join(MANUAL_DIR);
    let manual_ok = fs::symlink_metadata(&manual).is_ok_and(|m| m.file_type().is_dir());
    if !manual_ok {
        return Err(LoaderError::Contract { page: MANUAL_DIR.to_owned(), detail: String::from("manual directory is missing") });
    }
    collect_html(site, &manual, &mut pages)?;
    Ok(pages)
}

/// Everything the loader produces, before it is written.
#[derive(Debug)]
pub struct Output {
    pub sections: Vec<Section>,
    pub shell: String,
    pub pages: usize,
    pub az_entries: usize,
}

/// Reads the staged site at `site` and builds the sections and shell.
pub fn build(site: &Path) -> Result<Output, LoaderError> {
    let pages = indexed_pages(site)?;
    let mut sections = Vec::new();
    for rel in &pages {
        sections.extend(extract_page(rel, &read(&site.join(rel))?)?);
    }
    let az = extract_az(AZ_PAGE, &read(&site.join(AZ_PAGE))?)?;
    let az_entries = az.len();
    sections.extend(az);
    for (i, s) in sections.iter_mut().enumerate() {
        s.id = i;
    }
    let shell = shell::build_shell(&read(&site.join(SHELL_SOURCE))?)?;
    Ok(Output { sections, shell, pages: pages.len(), az_entries })
}

/// Writes `bytes` to `path` through a uniquely created, synced sibling temp file and a rename.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), LoaderError> {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("out");
    let pid = std::process::id();
    let mut last_err = None;
    let mut created = None;
    for _ in 0..64u32 {
        let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let tmp = path.with_file_name(format!(".{name}.{pid}.{seq}.tmp"));
        match fs::OpenOptions::new().write(true).create_new(true).open(&tmp) {
            Ok(file) => {
                created = Some((tmp, file));
                break;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                last_err = Some((tmp, e));
            }
            Err(e) => return Err(io_error(&tmp, &e)),
        }
    }
    let Some((tmp, mut file)) = created else {
        let (tmp, e) = last_err.unwrap_or_else(|| {
            (path.to_path_buf(), std::io::Error::new(std::io::ErrorKind::AlreadyExists, "temp file collision"))
        });
        return Err(io_error(&tmp, &e));
    };
    if let Err(e) = file.write_all(bytes).and_then(|()| file.sync_all()) {
        drop(file);
        let _ = fs::remove_file(&tmp);
        return Err(io_error(&tmp, &e));
    }
    drop(file);
    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(io_error(path, &e));
    }
    Ok(())
}

/// Builds from `site` and writes `sections.json` and `shell.html` into `out`.
pub fn run(site: &Path, out: &Path) -> Result<Output, LoaderError> {
    let output = build(site)?;
    fs::create_dir_all(out).map_err(|e| io_error(out, &e))?;
    let json = serde_json::to_vec(&output.sections).map_err(|e| LoaderError::Json(e.to_string()))?;
    write_atomic(&out.join("sections.json"), &json)?;
    write_atomic(&out.join("shell.html"), output.shell.as_bytes())?;
    Ok(output)
}
