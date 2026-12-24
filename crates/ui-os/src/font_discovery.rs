//! Shared bounded host and `CURVEBOOK_FONTS_DIR` SFNT font discovery (`CB-407`, `CB-436`, `CB-488`).
//!
//! Both `egui_shell::fonts` (`fontdb::Database`) and `theme::FontBook` (`curvebook_text::TrueTypeFont`)
//! consume this single pipeline so `CURVEBOOK_FONTS_DIR` manifest/subdirectory layouts, symlink
//! containment, file-count limits, and aggregate byte budgets stay strictly aligned.

use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, OnceLock};

use curvebook_platform::fs::{read_regular_file_bytes_if_exists, read_regular_file_bytes_no_symlink_if_exists};

pub const MAX_FONT_FILE_BYTES: usize = 48 * 1024 * 1024;
pub const MAX_MANIFEST_BYTES: usize = 256 * 1024;
pub const MAX_ENV_FONT_FILES: usize = 48;
pub const MAX_OS_FONT_FILES: usize = 36;
pub const MAX_TOTAL_FONT_BYTES: usize = 256 * 1024 * 1024;
pub const MAX_DIR_DEPTH: usize = 3;

#[derive(Debug, Clone)]
pub struct DiscoveredFont {
    pub label: String,
    pub bytes: Arc<Vec<u8>>,
}

#[must_use]
pub fn is_sfnt_extension(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|ext| {
        ext.eq_ignore_ascii_case("ttf") || ext.eq_ignore_ascii_case("otf") || ext.eq_ignore_ascii_case("ttc") || ext.eq_ignore_ascii_case("otc")
    })
}

pub fn read_font_bytes_bounded(path: &Path, remaining_budget: &mut usize, reject_symlink: bool) -> Option<Arc<Vec<u8>>> {
    let max_bytes = MAX_FONT_FILE_BYTES.min(*remaining_budget);
    if max_bytes == 0 {
        return None;
    }
    let bytes = if reject_symlink {
        read_regular_file_bytes_no_symlink_if_exists(path, max_bytes).ok()??
    } else {
        read_regular_file_bytes_if_exists(path, max_bytes).ok()??
    };
    if bytes.is_empty() {
        return None;
    }
    *remaining_budget = remaining_budget.saturating_sub(bytes.len());
    Some(Arc::new(bytes))
}

/// Discover bounded SFNT font blobs inside `dir` (supporting `fonts/manifest.txt`, `manifest.txt`,
/// and bounded recursive subdirectory traversal with strict symlink and canonical containment checks).
#[must_use]
pub fn discover_env_fonts_in_dir(dir: &Path) -> Vec<DiscoveredFont> {
    let mut loaded_paths = HashSet::new();
    let mut out = Vec::new();
    let mut remaining_budget = MAX_TOTAL_FONT_BYTES;

    let manifest_specs = [(dir.join("fonts").join("manifest.txt"), dir.join("fonts")), (dir.join("manifest.txt"), dir.to_path_buf())];
    for (manifest_path, base_dir) in manifest_specs {
        let Ok(canonical_base) = std::fs::canonicalize(&base_dir) else {
            continue;
        };
        if let Ok(Some(manifest_bytes)) = read_regular_file_bytes_no_symlink_if_exists(&manifest_path, MAX_MANIFEST_BYTES)
            && let Ok(text) = String::from_utf8(manifest_bytes)
        {
            for line in text.lines() {
                if out.len() >= MAX_ENV_FONT_FILES || remaining_budget == 0 {
                    break;
                }
                let rel = line.split('#').next().unwrap_or_default().trim();
                if rel.is_empty() {
                    continue;
                }
                let rel_path = Path::new(rel);
                if rel_path.is_absolute() || !rel_path.components().all(|c| matches!(c, Component::Normal(_))) {
                    continue;
                }
                let candidate = base_dir.join(rel_path);
                if !std::fs::symlink_metadata(&candidate).is_ok_and(|meta| meta.file_type().is_file()) {
                    continue;
                }
                let Ok(canonical_candidate) = std::fs::canonicalize(&candidate) else {
                    continue;
                };
                if !canonical_candidate.starts_with(&canonical_base) {
                    continue;
                }
                if is_sfnt_extension(&canonical_candidate)
                    && !loaded_paths.contains(&canonical_candidate)
                    && let Some(bytes) = read_font_bytes_bounded(&canonical_candidate, &mut remaining_budget, true)
                {
                    let label = canonical_candidate.to_string_lossy().into_owned();
                    loaded_paths.insert(canonical_candidate);
                    out.push(DiscoveredFont { label, bytes });
                }
            }
        }
    }

    if let Ok(canonical_dir) = std::fs::canonicalize(dir) {
        let mut discovered = Vec::new();
        collect_sfnt_files_bounded(dir, 0, MAX_ENV_FONT_FILES, true, &|_| true, &mut discovered);
        discovered.sort();
        for path in discovered {
            if out.len() >= MAX_ENV_FONT_FILES || remaining_budget == 0 {
                break;
            }
            if !std::fs::symlink_metadata(&path).is_ok_and(|meta| meta.file_type().is_file()) {
                continue;
            }
            let Ok(dedup_key) = std::fs::canonicalize(&path) else {
                continue;
            };
            if !dedup_key.starts_with(&canonical_dir) {
                continue;
            }
            if !loaded_paths.contains(&dedup_key)
                && let Some(bytes) = read_font_bytes_bounded(&dedup_key, &mut remaining_budget, true)
            {
                let label = dedup_key.to_string_lossy().into_owned();
                loaded_paths.insert(dedup_key);
                out.push(DiscoveredFont { label, bytes });
            }
        }
    }

    out
}

static HOST_FONTS: OnceLock<Vec<DiscoveredFont>> = OnceLock::new();

#[must_use]
pub fn cached_host_fonts() -> &'static [DiscoveredFont] {
    HOST_FONTS.get_or_init(discover_host_fonts)
}

/// Spawn a bounded one-shot background thread to populate [`cached_host_fonts`] ahead of first use.
///
/// Repeated calls are no-ops. If thread creation fails, [`cached_host_fonts`] still initializes
/// lazily on demand without panicking.
pub fn start_host_font_warmup() {
    static WARMUP_STARTED: std::sync::Once = std::sync::Once::new();
    WARMUP_STARTED.call_once(|| {
        if HOST_FONTS.get().is_none() {
            let _ = std::thread::Builder::new().name(String::from("cb-host-font-warmup")).spawn(|| {
                let _ = cached_host_fonts();
            });
        }
    });
}

/// Block until host OS font discovery has finished populating [`cached_host_fonts`].
///
/// Used by tests and explicit locale switches so CJK/system font fallback chains never shift
/// mid-frame or mid-test while background warm-up is scanning host font directories.
pub fn wait_for_host_fonts() -> &'static [DiscoveredFont] {
    cached_host_fonts()
}

fn discover_host_fonts() -> Vec<DiscoveredFont> {
    let mut seen_paths = HashSet::new();
    let mut fonts = Vec::new();
    let mut remaining_budget = MAX_TOTAL_FONT_BYTES;

    for candidate in curated_os_font_candidates() {
        if fonts.len() >= MAX_OS_FONT_FILES || remaining_budget == 0 {
            break;
        }
        let path = Path::new(candidate);
        if !seen_paths.contains(path)
            && let Some(bytes) = read_font_bytes_bounded(path, &mut remaining_budget, false)
        {
            seen_paths.insert(path.to_path_buf());
            fonts.push(DiscoveredFont { label: (*candidate).to_owned(), bytes });
        }
    }

    let curated_found = !fonts.is_empty();
    let mut dir_candidates = Vec::new();
    let keep_host_font =
        |path: &Path| !is_skipped_huge_bitmap_font(path) && !seen_paths.contains(path) && (!curated_found || is_relevant_host_font_filename(path));
    for dir in os_font_directories() {
        if dir_candidates.len() >= MAX_OS_FONT_FILES * 2 {
            break;
        }
        collect_sfnt_files_bounded(&dir, 0, MAX_OS_FONT_FILES * 2, false, &keep_host_font, &mut dir_candidates);
    }
    dir_candidates.sort();
    for path in dir_candidates {
        if fonts.len() >= MAX_OS_FONT_FILES || remaining_budget == 0 {
            break;
        }
        if seen_paths.contains(&path) {
            continue;
        }
        if let Some(bytes) = read_font_bytes_bounded(&path, &mut remaining_budget, false) {
            let label = path.to_string_lossy().into_owned();
            seen_paths.insert(path);
            fonts.push(DiscoveredFont { label, bytes });
        }
    }

    fonts
}

fn os_font_directories() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
            dirs.push(PathBuf::from(home).join("Library/Fonts"));
        }
        dirs.push(PathBuf::from("/Library/Fonts"));
        dirs.push(PathBuf::from("/System/Library/Fonts/Supplemental"));
        dirs.push(PathBuf::from("/System/Library/Fonts"));
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(local) = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()) {
            dirs.push(PathBuf::from(local).join("Microsoft/Windows/Fonts"));
        }
        if let Some(win) = std::env::var_os("WINDIR").filter(|v| !v.is_empty()) {
            dirs.push(PathBuf::from(win).join("Fonts"));
        } else {
            dirs.push(PathBuf::from(r"C:\Windows\Fonts"));
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        dirs.extend(linux_os_font_directories_with_env(&|k| std::env::var_os(k)));
    }
    dirs
}

#[cfg(any(all(unix, not(target_os = "macos")), test))]
fn linux_os_font_directories_with_env(env_get: &impl Fn(&str) -> Option<std::ffi::OsString>) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    // Per the XDG Base Directory Specification, relative `XDG_DATA_HOME` paths must be ignored.
    if let Some(data_home) = env_get("XDG_DATA_HOME").map(PathBuf::from).filter(|p| p.is_absolute()) {
        dirs.push(data_home.join("fonts"));
    } else if let Some(home) = env_get("HOME").filter(|v| !v.is_empty()) {
        let home_dir = PathBuf::from(home);
        dirs.push(home_dir.join(".local/share/fonts"));
        dirs.push(home_dir.join(".fonts"));
    }
    dirs.push(PathBuf::from("/usr/local/share/fonts"));
    dirs.push(PathBuf::from("/usr/share/fonts"));
    dirs
}

#[cfg(any(target_os = "windows", test))]
const WINDOWS_CURATED_OS_FONT_CANDIDATES: &[&str] = &[
    r"C:\Windows\Fonts\SegUIVar.ttf",
    r"C:\Windows\Fonts\segoeui.ttf",
    r"C:\Windows\Fonts\segoeuib.ttf",
    r"C:\Windows\Fonts\arial.ttf",
    r"C:\Windows\Fonts\arialbd.ttf",
    r"C:\Windows\Fonts\tahoma.ttf",
    r"C:\Windows\Fonts\consola.ttf",
    r"C:\Windows\Fonts\cour.ttf",
    r"C:\Windows\Fonts\seguisym.ttf",
    r"C:\Windows\Fonts\msyh.ttc",
    r"C:\Windows\Fonts\msjh.ttc",
    r"C:\Windows\Fonts\msgothic.ttc",
    r"C:\Windows\Fonts\malgun.ttf",
];

fn curated_os_font_candidates() -> &'static [&'static str] {
    #[cfg(target_os = "macos")]
    {
        &[
            "/System/Library/Fonts/SFNS.ttf",
            "/System/Library/Fonts/HelveticaNeue.ttc",
            "/System/Library/Fonts/LucidaGrande.ttc",
            "/System/Library/Fonts/Helvetica.ttc",
            "/System/Library/Fonts/Supplemental/Arial.ttf",
            "/System/Library/Fonts/Supplemental/Arial Bold.ttf",
            "/System/Library/Fonts/SFNSMono.ttf",
            "/System/Library/Fonts/Menlo.ttc",
            "/System/Library/Fonts/Supplemental/Courier New.ttf",
            "/System/Library/Fonts/Apple Symbols.ttf",
            "/System/Library/Fonts/Supplemental/Arial Unicode.ttf",
            "/System/Library/Fonts/Hiragino Sans GB.ttc",
            "/System/Library/Fonts/AppleSDGothicNeo.ttc",
            "/System/Library/Fonts/GeezaPro.ttc",
            "/System/Library/Fonts/Supplemental/Damascus.ttc",
            "/System/Library/Fonts/Supplemental/ArialHB.ttc",
            "/System/Library/Fonts/SFArabic.ttf",
        ]
    }
    #[cfg(target_os = "windows")]
    {
        WINDOWS_CURATED_OS_FONT_CANDIDATES
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        &[
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationMono-Regular.ttf",
            "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
            "/usr/share/fonts/truetype/noto/NotoSans-Bold.ttf",
            "/usr/share/fonts/truetype/noto/NotoSansMono-Regular.ttf",
            "/usr/share/fonts/truetype/noto/NotoSansArabic-Regular.ttf",
            "/usr/share/fonts/truetype/noto/NotoSansHebrew-Regular.ttf",
            "/usr/share/fonts/TTF/DejaVuSans.ttf",
            "/usr/share/fonts/TTF/DejaVuSans-Bold.ttf",
            "/usr/share/fonts/TTF/DejaVuSansMono.ttf",
            "/usr/share/fonts/noto/NotoSans-Regular.ttf",
            "/usr/share/fonts/noto/NotoSansArabic-Regular.ttf",
            "/usr/share/fonts/noto/NotoSansHebrew-Regular.ttf",
            "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
        ]
    }
}

fn is_skipped_huge_bitmap_font(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let lower = name.to_ascii_lowercase();
    lower.contains("emoji") || lower.contains("lastresort")
}

fn is_relevant_host_font_filename(path: &Path) -> bool {
    const RELEVANT_TOKENS: &[&str] = &[
        "sans",
        "mono",
        "inter",
        "dejavu",
        "liberation",
        "noto",
        "ubuntu",
        "roboto",
        "cantarell",
        "segoe",
        "arial",
        "helvetica",
        "sfns",
        "sfpro",
        "sfarabic",
        "sfcompact",
        "menlo",
        "consola",
        "courier",
        "symbol",
        "stix",
        "cambria",
        "hiragino",
        "pingfang",
        "heiti",
        "gothic",
        "mincho",
        "meiryo",
        "malgun",
        "msyh",
        "yahei",
        "msjh",
        "jhenghei",
        "simhei",
        "simsun",
        "geeza",
        "damascus",
        "tahoma",
        "arabic",
        "hebrew",
        "cjk",
        "han",
        "apple",
        "lucida",
        "fira",
        "source",
        "ibm",
        "plex",
        "jetbrains",
        "hack",
        "cascadia",
    ];
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let lower = name.to_ascii_lowercase();
    RELEVANT_TOKENS.iter().any(|tok| lower.contains(tok))
}

fn collect_sfnt_files_bounded(dir: &Path, depth: usize, cap: usize, reject_symlinks: bool, keep: &dyn Fn(&Path) -> bool, out: &mut Vec<PathBuf>) {
    if depth > MAX_DIR_DEPTH || out.len() >= cap {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut subdirs = Vec::new();
    let mut files = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_dir() {
            subdirs.push(path);
        } else if is_sfnt_extension(&path) && (!reject_symlinks || ft.is_file()) && keep(&path) {
            files.push(path);
        }
    }
    files.sort();
    for path in files {
        if out.len() >= cap {
            return;
        }
        out.push(path);
    }
    subdirs.sort();
    for sub in subdirs {
        if out.len() >= cap {
            return;
        }
        collect_sfnt_files_bounded(&sub, depth + 1, cap, reject_symlinks, keep, out);
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::{collect_sfnt_files_bounded, is_relevant_host_font_filename};

    #[test]
    fn windows_traditional_chinese_jhenghei_is_curated_and_matched_by_filename_filter() {
        assert!(
            super::WINDOWS_CURATED_OS_FONT_CANDIDATES.contains(&r"C:\Windows\Fonts\msjh.ttc"),
            "Windows curated host fonts must include Microsoft JhengHei (msjh.ttc) for zh-TW (CB-1989)"
        );
        for candidate in [r"C:\Windows\Fonts\msjh.ttc", r"D:\Windows\Fonts\MSJH.TTC", "msjhbd.ttc", "MicrosoftJhengHei.ttf"] {
            assert!(is_relevant_host_font_filename(Path::new(candidate)), "relevant host font filter must accept `{candidate}` (CB-1989)");
        }
    }

    #[test]
    fn cb_605_collect_sfnt_files_filters_before_hitting_cap() {
        let dir = std::env::temp_dir().join(format!(
            "cb-font-disc-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos())
        ));
        std::fs::create_dir_all(&dir).expect("create temp font dir");
        // Create 10 irrelevant files sorting alphabetically before "NotoSans-Regular.ttf".
        for i in 0..10 {
            let p = dir.join(format!("AaaIrrelevant{i:02}.ttf"));
            std::fs::write(&p, b"stub").expect("write stub font");
        }
        let target = dir.join("NotoSans-Regular.ttf");
        std::fs::write(&target, b"stub").expect("write target font");

        let mut out: Vec<PathBuf> = Vec::new();
        let keep = |p: &Path| is_relevant_host_font_filename(p);
        collect_sfnt_files_bounded(&dir, 0, 4, false, &keep, &mut out);

        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(out, vec![target], "relevant font sorting after >cap irrelevant files must still be discovered");
    }

    #[cfg(unix)]
    #[test]
    fn linux_font_dirs_ignore_relative_xdg_data_home_and_accept_absolute() {
        use std::ffi::OsString;

        let rel_dirs = super::linux_os_font_directories_with_env(&|k| match k {
            "XDG_DATA_HOME" => Some(OsString::from("relative/xdg-data")),
            "HOME" => Some(OsString::from("/opt/scientist")),
            _ => None,
        });
        assert!(
            rel_dirs.contains(&PathBuf::from("/opt/scientist/.local/share/fonts")),
            "relative XDG_DATA_HOME must fall back to $HOME/.local/share/fonts: {rel_dirs:?}"
        );
        assert!(!rel_dirs.iter().any(|p| p.starts_with("relative")), "relative XDG_DATA_HOME must never be included: {rel_dirs:?}");

        let abs_dirs = super::linux_os_font_directories_with_env(&|k| match k {
            "XDG_DATA_HOME" => Some(OsString::from("/opt/xdg/share")),
            "HOME" => Some(OsString::from("/opt/scientist")),
            _ => None,
        });
        assert_eq!(abs_dirs.first(), Some(&PathBuf::from("/opt/xdg/share/fonts")));
    }

    #[cfg(unix)]
    #[test]
    fn env_font_discovery_rejects_symlink_manifest_and_font_file() {
        use std::os::unix::fs::symlink;

        let base = std::env::temp_dir().join(format!(
            "cb-font-symlink-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos())
        ));
        let env_dir = base.join("env");
        let outside_dir = base.join("outside");
        std::fs::create_dir_all(&env_dir).expect("create env dir");
        std::fs::create_dir_all(&outside_dir).expect("create outside dir");

        let real_font = outside_dir.join("Real.ttf");
        std::fs::write(&real_font, b"sfnt-bytes").expect("write outside font");
        let real_manifest = outside_dir.join("manifest.txt");
        std::fs::write(&real_manifest, "Real.ttf\n").expect("write outside manifest");

        let sym_font = env_dir.join("Linked.ttf");
        let sym_manifest = env_dir.join("manifest.txt");
        symlink(&real_font, &sym_font).expect("symlink font");
        symlink(&real_manifest, &sym_manifest).expect("symlink manifest");

        let mut budget = super::MAX_TOTAL_FONT_BYTES;
        assert!(super::read_font_bytes_bounded(&sym_font, &mut budget, true).is_none(), "symlink font must be rejected");
        assert!(super::discover_env_fonts_in_dir(&env_dir).is_empty(), "symlink manifest and font must be rejected");

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn host_font_warmup_and_wait_barrier_completes_deterministically() {
        super::start_host_font_warmup();
        super::start_host_font_warmup();
        let waited = super::wait_for_host_fonts();
        let cached = super::cached_host_fonts();
        assert!(std::ptr::eq(waited.as_ptr(), cached.as_ptr()));
        assert_eq!(waited.len(), cached.len());
    }
}
