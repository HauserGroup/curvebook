use std::sync::{Arc, OnceLock};

use super::{FontBytes, FontSourceTier, LoadedFontFace, append_faces_from_bytes};

const MAX_HOST_FONT_BYTES: usize = 64 * 1024 * 1024;
const MAX_DIR_FONTS: usize = 64;
const MAX_DIR_TOTAL_BYTES: usize = 128 * 1024 * 1024;
const MAX_DIR_MANIFEST_CANDIDATES: usize = 256;

fn is_safe_relative_manifest_path(rel: &str) -> bool {
    if rel.is_empty() {
        return false;
    }
    if let [first, b':', ..] = rel.as_bytes()
        && first.is_ascii_alphabetic()
    {
        return false;
    }
    let path = std::path::Path::new(rel);
    if path.is_absolute() {
        return false;
    }
    let mut has_normal = false;
    for comp in path.components() {
        match comp {
            std::path::Component::Normal(part) => {
                let s = part.to_string_lossy();
                if s.starts_with('\\') || s.split('\\').any(|seg| seg == "..") {
                    return false;
                }
                has_normal = true;
            }
            _ => return false,
        }
    }
    has_normal
}

struct DirFontLoadBudget {
    seen_canon: std::collections::HashSet<std::path::PathBuf>,
    loaded_files: usize,
    attempted_files: usize,
    loaded_bytes: usize,
}

impl DirFontLoadBudget {
    fn new() -> Self {
        Self { seen_canon: std::collections::HashSet::new(), loaded_files: 0, attempted_files: 0, loaded_bytes: 0 }
    }

    const fn exhausted(&self) -> bool {
        self.loaded_files >= MAX_DIR_FONTS || self.loaded_bytes >= MAX_DIR_TOTAL_BYTES
    }
}

fn resolve_contained_regular_file(root: &std::path::Path, root_canon: &std::path::Path, candidate: &std::path::Path) -> Option<std::path::PathBuf> {
    let rel = candidate.strip_prefix(root).ok()?;
    let mut cursor = root.to_path_buf();
    let mut comps = rel.components().peekable();
    let mut saw_file = false;
    while let Some(comp) = comps.next() {
        let std::path::Component::Normal(part) = comp else {
            return None;
        };
        cursor.push(part);
        let ft = std::fs::symlink_metadata(&cursor).ok()?.file_type();
        if ft.is_symlink() {
            return None;
        }
        if comps.peek().is_some() {
            if !ft.is_dir() {
                return None;
            }
        } else {
            if !ft.is_file() {
                return None;
            }
            saw_file = true;
        }
    }
    if !saw_file {
        return None;
    }
    let canon = cursor.canonicalize().ok()?;
    canon.starts_with(root_canon).then_some(canon)
}

fn try_load_contained_font_file(
    root: &std::path::Path,
    root_canon: &std::path::Path,
    candidate: &std::path::Path,
    tier: FontSourceTier,
    budget: &mut DirFontLoadBudget,
    out: &mut Vec<Arc<LoadedFontFace>>,
) {
    if budget.exhausted() {
        return;
    }
    let Some(canon) = resolve_contained_regular_file(root, root_canon, candidate) else {
        return;
    };
    if !budget.seen_canon.insert(canon.clone()) {
        return;
    }
    budget.attempted_files = budget.attempted_files.saturating_add(1);
    let max_bytes = MAX_HOST_FONT_BYTES.min(MAX_DIR_TOTAL_BYTES.saturating_sub(budget.loaded_bytes));
    if max_bytes == 0 {
        return;
    }
    let Some(bytes) = read_regular_bytes_bounded_impl(&canon, max_bytes, false) else {
        return;
    };
    let byte_len = bytes.len();
    let before = out.len();
    let label = candidate.to_string_lossy();
    let shared = FontBytes::Shared(Arc::new(bytes));
    append_faces_from_bytes(&label, &shared, tier, false, out);
    if out.len() > before {
        budget.loaded_files = budget.loaded_files.saturating_add(1);
        budget.loaded_bytes = budget.loaded_bytes.saturating_add(byte_len);
    }
}

pub(super) fn load_faces_from_dir(dir: &std::path::Path, tier: FontSourceTier, out: &mut Vec<Arc<LoadedFontFace>>) {
    let Ok(dir_canon) = dir.canonicalize() else {
        return;
    };
    let mut budget = DirFontLoadBudget::new();
    let manifest_specs = [(dir.join("fonts").join("manifest.txt"), dir.join("fonts")), (dir.join("manifest.txt"), dir.to_path_buf())];
    for (manifest_path, base_dir) in manifest_specs {
        if budget.exhausted() || budget.attempted_files >= MAX_DIR_MANIFEST_CANDIDATES {
            break;
        }
        let Some(manifest_canon) = resolve_contained_regular_file(dir, &dir_canon, &manifest_path) else {
            continue;
        };
        if let Ok(text) = read_regular_text_no_symlink(&manifest_canon, 256 * 1024) {
            for line in text.lines() {
                if budget.exhausted() || budget.attempted_files >= MAX_DIR_MANIFEST_CANDIDATES {
                    break;
                }
                let raw_line = line.split('#').next().unwrap_or_default().trim();
                let rel = if let Some((first, rest)) = raw_line.split_once(char::is_whitespace)
                    && (first.eq_ignore_ascii_case("ui") || first.eq_ignore_ascii_case("export"))
                {
                    rest.trim()
                } else {
                    raw_line
                };
                if !is_safe_relative_manifest_path(rel) {
                    continue;
                }
                let candidate = base_dir.join(rel);
                try_load_contained_font_file(dir, &dir_canon, &candidate, tier, &mut budget, out);
            }
        }
    }

    if budget.exhausted() {
        return;
    }
    let mut discovered = Vec::new();
    collect_font_files_bounded(dir, 0, &mut discovered);
    discovered.sort();
    for path in discovered {
        if budget.exhausted() {
            break;
        }
        try_load_contained_font_file(dir, &dir_canon, &path, tier, &mut budget, out);
    }
}

fn collect_font_files_bounded(dir: &std::path::Path, depth: usize, out: &mut Vec<std::path::PathBuf>) {
    if depth > 3 || out.len() >= MAX_DIR_FONTS {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut items: Vec<(std::path::PathBuf, std::fs::FileType)> =
        entries.flatten().filter_map(|e| e.file_type().ok().map(|ft| (e.path(), ft))).collect();
    items.sort_by(|a, b| a.0.cmp(&b.0));
    for (path, ft) in items {
        if out.len() >= MAX_DIR_FONTS {
            break;
        }
        if ft.is_symlink() {
            continue;
        }
        if ft.is_dir() {
            collect_font_files_bounded(&path, depth + 1, out);
        } else if ft.is_file() && is_sfnt_extension(&path) {
            out.push(path);
        }
    }
}

fn is_sfnt_extension(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("ttf") || ext.eq_ignore_ascii_case("otf") || ext.eq_ignore_ascii_case("ttc"))
}

fn load_font_file(path: &std::path::Path, tier: FontSourceTier, is_script_fallback: bool, out: &mut Vec<Arc<LoadedFontFace>>) -> bool {
    let Some(bytes) = read_regular_bytes_bounded_impl(path, MAX_HOST_FONT_BYTES, true) else {
        return false;
    };
    let before = out.len();
    let label = path.to_string_lossy();
    let shared = FontBytes::Shared(Arc::new(bytes));
    append_faces_from_bytes(&label, &shared, tier, is_script_fallback, out);
    out.len() > before
}

fn read_regular_text_no_symlink(path: &std::path::Path, max_bytes: usize) -> Result<String, ()> {
    let bytes = read_regular_bytes_bounded_impl(path, max_bytes, false).ok_or(())?;
    String::from_utf8(bytes).map_err(|_| ())
}

fn read_regular_bytes_bounded_impl(path: &std::path::Path, max_bytes: usize, allow_symlinks: bool) -> Option<Vec<u8>> {
    use std::io::Read;
    let pre_meta = if allow_symlinks { std::fs::metadata(path).ok()? } else { std::fs::symlink_metadata(path).ok()? };
    if (!allow_symlinks && pre_meta.file_type().is_symlink())
        || !pre_meta.file_type().is_file()
        || pre_meta.len() > u64::try_from(max_bytes).unwrap_or(u64::MAX)
    {
        return None;
    }
    let file = std::fs::File::open(path).ok()?;
    let fd_meta = file.metadata().ok()?;
    if !fd_meta.file_type().is_file() || fd_meta.len() > u64::try_from(max_bytes).unwrap_or(u64::MAX) {
        return None;
    }
    let cap = usize::try_from(fd_meta.len()).unwrap_or(0).min(max_bytes);
    let mut bytes = Vec::with_capacity(cap);
    let take_cap = u64::try_from(max_bytes).unwrap_or(u64::MAX).saturating_add(1);
    file.take(take_cap).read_to_end(&mut bytes).ok()?;
    (bytes.len() <= max_bytes).then_some(bytes)
}

pub(super) fn cached_host_system_faces() -> &'static Vec<Arc<LoadedFontFace>> {
    static HOST_FACES: OnceLock<Vec<Arc<LoadedFontFace>>> = OnceLock::new();
    HOST_FACES.get_or_init(discover_host_system_faces)
}

fn discover_host_system_faces() -> Vec<Arc<LoadedFontFace>> {
    const PRIMARY_CANDIDATES: &[&str] = &[
        // macOS sans / mono / serif
        "/System/Library/Fonts/Supplemental/Arial.ttf",
        "/System/Library/Fonts/Supplemental/Arial Bold.ttf",
        "/System/Library/Fonts/Supplemental/Arial Italic.ttf",
        "/System/Library/Fonts/Supplemental/Arial Bold Italic.ttf",
        "/System/Library/Fonts/Helvetica.ttc",
        "/System/Library/Fonts/Geneva.ttf",
        "/System/Library/Fonts/SFNS.ttf",
        "/System/Library/Fonts/SFNSItalic.ttf",
        "/System/Library/Fonts/Supplemental/Courier New.ttf",
        "/System/Library/Fonts/Supplemental/Courier New Bold.ttf",
        "/System/Library/Fonts/Supplemental/Courier New Italic.ttf",
        "/System/Library/Fonts/Supplemental/Courier New Bold Italic.ttf",
        "/System/Library/Fonts/SFNSMono.ttf",
        "/System/Library/Fonts/Monaco.ttf",
        "/System/Library/Fonts/Menlo.ttc",
        "/System/Library/Fonts/Supplemental/Times New Roman.ttf",
        "/System/Library/Fonts/Supplemental/Times New Roman Bold.ttf",
        "/System/Library/Fonts/Supplemental/Times New Roman Italic.ttf",
        "/System/Library/Fonts/Supplemental/Times New Roman Bold Italic.ttf",
        "/System/Library/Fonts/NewYork.ttf",
        "/System/Library/Fonts/NewYorkItalic.ttf",
        // Linux sans / mono / serif (Liberation first: metrically compatible with Arial/Core-14 Helvetica)
        "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationSans-Italic.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationSans-BoldItalic.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationMono-Regular.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationSerif-Regular.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans-Oblique.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans-BoldOblique.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSansMono-Bold.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSerif.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSerif-Bold.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSerif-Italic.ttf",
        "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
        "/usr/share/fonts/truetype/noto/NotoSans-Bold.ttf",
        "/usr/share/fonts/truetype/noto/NotoSansMono-Regular.ttf",
        "/usr/share/fonts/truetype/noto/NotoSerif-Regular.ttf",
        "/usr/share/fonts/TTF/DejaVuSans.ttf",
        "/usr/share/fonts/TTF/DejaVuSansMono.ttf",
        "/usr/share/fonts/TTF/DejaVuSerif.ttf",
        // Windows sans / mono / serif
        "C:\\Windows\\Fonts\\segoeui.ttf",
        "C:\\Windows\\Fonts\\segoeuib.ttf",
        "C:\\Windows\\Fonts\\segoeuii.ttf",
        "C:\\Windows\\Fonts\\arial.ttf",
        "C:\\Windows\\Fonts\\arialbd.ttf",
        "C:\\Windows\\Fonts\\ariali.ttf",
        "C:\\Windows\\Fonts\\consola.ttf",
        "C:\\Windows\\Fonts\\consolab.ttf",
        "C:\\Windows\\Fonts\\cour.ttf",
        "C:\\Windows\\Fonts\\times.ttf",
        "C:\\Windows\\Fonts\\timesbd.ttf",
        "C:\\Windows\\Fonts\\timesi.ttf",
    ];
    const SCRIPT_FALLBACKS: &[&str] = &[
        "/System/Library/Fonts/Apple Symbols.ttf",
        "/System/Library/Fonts/SFArabic.ttf",
        "/System/Library/Fonts/SFHebrew.ttf",
        "/System/Library/Fonts/GeezaPro.ttc",
        "/System/Library/Fonts/ArialHB.ttc",
        "/System/Library/Fonts/Supplemental/Arial Unicode.ttf",
        "/usr/share/fonts/truetype/noto/NotoSansArabic-Regular.ttf",
        "/usr/share/fonts/truetype/noto/NotoSansHebrew-Regular.ttf",
        "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
        "C:\\Windows\\Fonts\\seguisym.ttf",
        "C:\\Windows\\Fonts\\msyh.ttc",
        "C:\\Windows\\Fonts\\msgothic.ttc",
        "C:\\Windows\\Fonts\\malgun.ttf",
    ];
    const LARGE_CJK_FALLBACKS: &[&str] = &[
        "/System/Library/Fonts/Supplemental/AppleGothic.ttf",
        "/System/Library/Fonts/Hiragino Sans GB.ttc",
        "/System/Library/Fonts/AppleSDGothicNeo.ttc",
    ];

    let mut out = Vec::new();
    for &path in PRIMARY_CANDIDATES {
        let _ = load_font_file(std::path::Path::new(path), FontSourceTier::HostPrimary, false, &mut out);
    }
    let mut loaded_cjk = false;
    for &path in SCRIPT_FALLBACKS {
        if load_font_file(std::path::Path::new(path), FontSourceTier::HostScriptFallback, true, &mut out)
            && (path.contains("Arial Unicode") || path.contains("CJK") || path.contains("msyh") || path.contains("msgothic"))
        {
            loaded_cjk = true;
        }
    }
    if !loaded_cjk {
        for &path in LARGE_CJK_FALLBACKS {
            let _ = load_font_file(std::path::Path::new(path), FontSourceTier::HostScriptFallback, true, &mut out);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use curvebook_testkit::TempDirGuard;

    use super::*;

    #[test]
    fn is_safe_relative_manifest_path_accepts_relative_and_rejects_traversal_and_absolute() {
        assert!(is_safe_relative_manifest_path("Regular.ttf"));
        assert!(is_safe_relative_manifest_path("fonts/Sans-Regular.otf"));

        assert!(!is_safe_relative_manifest_path(""));
        assert!(!is_safe_relative_manifest_path("/etc/passwd"));
        assert!(!is_safe_relative_manifest_path("../escape.ttf"));
        assert!(!is_safe_relative_manifest_path("sub/../escape.ttf"));
        assert!(!is_safe_relative_manifest_path("C:font.ttf"));
        assert!(!is_safe_relative_manifest_path("C:\\Windows\\Fonts\\font.ttf"));
        assert!(!is_safe_relative_manifest_path("sub\\..\\escape.ttf"));
        assert!(!is_safe_relative_manifest_path("\\leading.ttf"));
        assert!(!is_safe_relative_manifest_path("."));
        assert!(!is_safe_relative_manifest_path("./Regular.ttf"));
    }

    #[test]
    fn collect_font_files_bounded_respects_extension_depth_symlink_and_count_caps() {
        let guard = TempDirGuard::new("text-collect-fonts-bounded").expect("create temp dir");
        let root = guard.path();

        std::fs::write(root.join("a.ttf"), b"font").expect("write a.ttf");
        std::fs::write(root.join("b.OTF"), b"font").expect("write b.OTF");
        std::fs::write(root.join("c.ttc"), b"font").expect("write c.ttc");
        std::fs::write(root.join("notes.txt"), b"ignore").expect("write notes.txt");

        let depth3 = root.join("d1").join("d2").join("d3");
        let depth4 = depth3.join("d4");
        std::fs::create_dir_all(&depth4).expect("create nested dirs");
        std::fs::write(depth3.join("ok.ttf"), b"font").expect("write depth3 ok.ttf");
        std::fs::write(depth4.join("too_deep.ttf"), b"font").expect("write depth4 too_deep.ttf");

        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(root.join("a.ttf"), root.join("link.ttf")).expect("create symlink");
        }

        let mut found = Vec::new();
        collect_font_files_bounded(root, 0, &mut found);
        assert_eq!(found, vec![root.join("a.ttf"), root.join("b.OTF"), root.join("c.ttc"), depth3.join("ok.ttf")]);

        let cap_guard = TempDirGuard::new("text-collect-fonts-cap").expect("create cap temp dir");
        for i in 0..(MAX_DIR_FONTS + 8) {
            std::fs::write(cap_guard.path().join(format!("f_{i:03}.ttf")), b"font").expect("write font");
        }
        let mut capped = Vec::new();
        collect_font_files_bounded(cap_guard.path(), 0, &mut capped);
        assert_eq!(capped.len(), MAX_DIR_FONTS);
    }

    #[test]
    fn read_regular_text_no_symlink_reads_bounded_utf8_and_rejects_oversized_invalid_and_symlinks() {
        let guard = TempDirGuard::new("text-read-regular-no-symlink").expect("create temp dir");
        let root = guard.path();

        let manifest = root.join("manifest.txt");
        std::fs::write(&manifest, "ui Regular.ttf\n").expect("write manifest");
        assert_eq!(read_regular_text_no_symlink(&manifest, 64), Ok(String::from("ui Regular.ttf\n")));
        assert_eq!(read_regular_text_no_symlink(&manifest, 4), Err(()));

        let invalid_utf8 = root.join("invalid.txt");
        std::fs::write(&invalid_utf8, [0xFFu8, 0xFEu8]).expect("write invalid utf8");
        assert_eq!(read_regular_text_no_symlink(&invalid_utf8, 64), Err(()));

        assert_eq!(read_regular_text_no_symlink(root, 64), Err(()));
        assert_eq!(read_regular_text_no_symlink(&root.join("missing.txt"), 64), Err(()));

        #[cfg(unix)]
        {
            let link = root.join("manifest_link.txt");
            std::os::unix::fs::symlink(&manifest, &link).expect("create symlink");
            assert_eq!(read_regular_text_no_symlink(&link, 64), Err(()));
        }
    }
}

// ---------------------------------------------------------------------------
