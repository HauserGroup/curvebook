//! Bounded release-asset unpackers (zip, tar, AppImage, DMG, MSI) and archive-listing guards.

use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};

use crate::scan_util::{ensure_non_symlink_regular_file, read_non_symlink_regular_bytes, walk_tree_entries};
use crate::zip_read::ZipArchive;
use curvebook_platform::PlatformError;
use curvebook_platform::process::ProcessCommand;

use super::dist_visitor::scan_symlink_entry;
use super::{
    MAX_APPIMAGE_RUNTIME_SCAN_BYTES, MAX_ARCHIVE_ENTRIES, MAX_ARCHIVE_ENTRY_BYTES, MAX_ARCHIVE_UNCOMPRESSED_BYTES, MAX_CONTAINER_FILE_BYTES,
    MAX_MOUNTED_FILE_BYTES, RELEASE_ZIP_LIMITS, SUBPROCESS_IDLE_TIMEOUT, SUBPROCESS_STREAM_CAP_BYTES, SUBPROCESS_WALL_TIMEOUT, ToolConfig,
    read_prefix_bytes,
};

struct DmgMountGuard<'a> {
    tools: &'a ToolConfig,
    mountpoint: PathBuf,
    mounted: bool,
}
impl Drop for DmgMountGuard<'_> {
    fn drop(&mut self) {
        if self.mounted {
            let _ = detach_dmg_mount(self.tools, &self.mountpoint);
        }
    }
}

fn detach_dmg_mount(tools: &ToolConfig, mountpoint: &Path) -> Result<(), String> {
    let mnt = mountpoint.to_string_lossy();
    if build_cmd(tools, &tools.hdiutil_bin).args(["detach", mnt.as_ref()]).run().is_ok_and(|o| o.success) {
        return Ok(());
    }
    let forced = build_cmd(tools, &tools.hdiutil_bin)
        .args(["detach", "-force", mnt.as_ref()])
        .run()
        .map_err(|e| format!("hdiutil detach -force {mnt}: {e}"))?;
    if forced.success {
        Ok(())
    } else {
        Err(format!("hdiutil detach -force {mnt} failed ({:?}): {}", forced.status_code, String::from_utf8_lossy(&forced.stderr).trim()))
    }
}

fn write_staged_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write as _;
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(path)?;
    file.write_all(bytes)
}

pub(super) fn unpack_zip(asset_name: &str, path: &Path, stage_dir: &Path) -> Result<(), String> {
    let bytes = read_non_symlink_regular_bytes(path, MAX_CONTAINER_FILE_BYTES, asset_name)?;
    let zip = ZipArchive::from_bytes_with_limits(&bytes, RELEASE_ZIP_LIMITS).map_err(|e| format!("unpack `{asset_name}`: {e}"))?;
    if zip.is_empty() {
        return Err(format!("`{asset_name}`: ZIP archive contains zero files"));
    }
    let (mut seen_folded, mut expected_files) = (BTreeSet::new(), 0usize);
    for (entry_rel, payload) in zip.iter() {
        let safe_rel = validate_safe_archive_member_path(asset_name, entry_rel)?;
        if !seen_folded.insert(safe_rel.to_string_lossy().replace('\\', "/").to_ascii_lowercase()) {
            return Err(format!("`{asset_name}`: duplicate or case-colliding ZIP member path `{entry_rel}`"));
        }
        let out_path = stage_dir.join(&safe_rel);
        if let Some(parent) = out_path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("mkdir for `{asset_name}!{entry_rel}`: {e}"))?;
        }
        write_staged_file(&out_path, payload).map_err(|e| format!("write `{asset_name}!{entry_rel}`: {e}"))?;
        expected_files += 1;
    }
    verify_unpacked_regular_file_count(asset_name, stage_dir, expected_files)
}

fn verify_unpacked_regular_file_count(asset_name: &str, stage_dir: &Path, expected: usize) -> Result<(), String> {
    let mut files = Vec::new();
    crate::scan_util::collect_dist_files(stage_dir, stage_dir, &mut files)?;
    if files.len() != expected {
        return Err(format!(
            "`{asset_name}`: extracted {} regular file(s) but archive listing declared {expected} (possible overwrite or hidden entry)",
            files.len()
        ));
    }
    Ok(())
}

pub(super) fn unpack_tarball(tools: &ToolConfig, asset_name: &str, archive_path: &Path, stage_dir: &Path) -> Result<(), String> {
    if read_prefix_bytes(archive_path, 2).map_err(|e| format!("read header `{asset_name}`: {e}"))?.as_slice() != [0x1f, 0x8b] {
        return Err(format!("`{asset_name}`: expected gzip header `1f 8b`"));
    }
    let (archive_str, stage_str) = (archive_path.to_string_lossy(), stage_dir.to_string_lossy());
    let (mut errors, mut listed) = (Vec::new(), None);
    for cand in [tools.tar_bin.as_str(), tools.bsdtar_bin.as_str()] {
        match build_cmd(tools, cand).args(["--numeric-owner", "-tvzf", archive_str.as_ref()]).run() {
            Ok(out) if out.success => {
                listed = Some((cand, out.stdout));
                break;
            }
            Ok(out) => errors.push(format!("{cand}: exit {:?} ({})", out.status_code, String::from_utf8_lossy(&out.stderr).trim())),
            Err(err) => errors.push(format!("{cand}: {err}")),
        }
    }
    let (chosen_tar, list_out) = listed.ok_or_else(|| format!("`{asset_name}`: cannot list entries via tar/bsdtar ({})", errors.join("; ")))?;
    let regular_files = validate_verbose_archive_listing(asset_name, &String::from_utf8_lossy(&list_out))?;
    run_checked_tool(tools, chosen_tar, &["-xzf", archive_str.as_ref(), "-C", stage_str.as_ref()], asset_name, "extract tarball")?;
    verify_unpacked_regular_file_count(asset_name, stage_dir, regular_files)
}

#[must_use]
pub(crate) fn find_squashfs_offset(bytes: &[u8]) -> Option<usize> {
    let mut search = 0usize;
    while let Some(rel) = bytes.get(search..).and_then(|s| s.windows(4).position(|w| w == b"hsqs")) {
        let off = search + rel;
        if let Some(sb) = bytes.get(off..off + 96)
            && let (Some(block_size), Some(comp_id), Some(block_log), Some(s_major), Some(s_minor)) = (
                sb.get(12..16).and_then(|s| <[u8; 4]>::try_from(s).ok()).map(u32::from_le_bytes),
                sb.get(20..22).and_then(|s| <[u8; 2]>::try_from(s).ok()).map(u16::from_le_bytes),
                sb.get(22..24).and_then(|s| <[u8; 2]>::try_from(s).ok()).map(u16::from_le_bytes),
                sb.get(28..30).and_then(|s| <[u8; 2]>::try_from(s).ok()).map(u16::from_le_bytes),
                sb.get(30..32).and_then(|s| <[u8; 2]>::try_from(s).ok()).map(u16::from_le_bytes),
            )
            && s_major == 4
            && s_minor == 0
            && (12..=20).contains(&block_log)
            && (1u32 << block_log) == block_size
            && (1..=6).contains(&comp_id)
        {
            return Some(off);
        }
        search = off + 1;
    }
    None
}

pub(super) fn unpack_appimage(
    tools: &ToolConfig,
    asset_name: &str,
    appimage_path: &Path,
    stage_dir: &Path,
    violations: &mut Vec<String>,
) -> Result<(), String> {
    let meta = ensure_non_symlink_regular_file(appimage_path, asset_name)?;
    let header_bytes =
        read_prefix_bytes(appimage_path, usize::try_from(meta.len()).unwrap_or(MAX_APPIMAGE_RUNTIME_SCAN_BYTES).min(MAX_APPIMAGE_RUNTIME_SCAN_BYTES))
            .map_err(|e| format!("read `{asset_name}` header: {e}"))?;
    let Some(off) = find_squashfs_offset(&header_bytes) else {
        return Err(format!(
            "`{asset_name}`: cannot unpack `.AppImage` (no embedded SquashFS 4.0 (`hsqs`) superblock found; `--appimage-extract` execution is disabled)"
        ));
    };
    if off > 0 {
        let runtime_label = format!("{asset_name}#runtime");
        let runtime_bytes = header_bytes.get(..off).ok_or_else(|| format!("`{asset_name}`: SquashFS offset {off} out of bounds"))?;
        violations.extend(
            crate::cleanroom::scan_compliance_bytes(&runtime_label, runtime_bytes)
                .into_iter()
                .map(|h| format!("{}:{}: [cleanroom] matched `{}`", h.path, h.line, h.signature)),
        );
        let brand_hits = crate::brands::scan_binary_runtime_bytes(&runtime_label, runtime_bytes);
        violations.extend(brand_hits.into_iter().map(|h| format!("{}:{}: [brands] `{}`", h.path, h.line, h.brand)));
    }
    let (dest, off_s) = (stage_dir.join("squashfs-root"), off.to_string());
    let (dest_s, app_s) = (dest.to_string_lossy(), appimage_path.to_string_lossy());
    let mut list_cmd = build_cmd(tools, &tools.unsquashfs_bin).arg("-ll");
    if off > 0 {
        list_cmd = list_cmd.args(["-o", off_s.as_str()]);
    }
    let list_out = match list_cmd.arg(app_s.as_ref()).run() {
        Ok(out) if out.success => out.stdout,
        Ok(out) => {
            let detail = format!("exit {:?}: {}", out.status_code, String::from_utf8_lossy(&out.stderr).trim());
            return Err(format!("`{asset_name}`: cannot list `.AppImage` SquashFS payload (unsquashfs -ll: {detail})"));
        }
        Err(err) => {
            return Err(format!("`{asset_name}`: cannot list `.AppImage` SquashFS payload (unsquashfs -ll: {err})"));
        }
    };
    let regular_files = validate_squashfs_listing(asset_name, &String::from_utf8_lossy(&list_out))?;
    let mut cmd = build_cmd(tools, &tools.unsquashfs_bin).arg("-no-progress");
    if off > 0 {
        cmd = cmd.args(["-o", off_s.as_str()]);
    }
    let detail = match cmd.args(["-d", dest_s.as_ref(), app_s.as_ref()]).run() {
        Ok(out) if out.success => return verify_unpacked_regular_file_count(asset_name, &dest, regular_files),
        Ok(out) => format!("exit {:?}: {}", out.status_code, String::from_utf8_lossy(&out.stderr).trim()),
        Err(err) => err.to_string(),
    };
    Err(format!("`{asset_name}`: cannot unpack `.AppImage` (unsquashfs: {detail}; `--appimage-extract` execution is disabled)"))
}

pub(super) fn unpack_dmg(
    tools: &ToolConfig,
    asset_name: &str,
    dmg_path: &Path,
    item_scratch: &Path,
    stage_dir: &Path,
    violations: &mut Vec<String>,
) -> Result<(), String> {
    if !tools.allow_dmg {
        return Err(format!("`{asset_name}`: cannot unpack macOS `.dmg` disk image on non-macOS host (run `release-scan` on macOS)"));
    }
    let mountpoint = item_scratch.join("dmg-mnt");
    std::fs::create_dir_all(&mountpoint).map_err(|e| format!("mkdir dmg-mnt for `{asset_name}`: {e}"))?;
    let (mnt_s, dmg_s) = (mountpoint.to_string_lossy(), dmg_path.to_string_lossy());
    run_checked_tool(
        tools,
        &tools.hdiutil_bin,
        &["attach", "-readonly", "-nobrowse", "-noautoopen", "-mountpoint", mnt_s.as_ref(), dmg_s.as_ref()],
        asset_name,
        "attach `.dmg` read-only via hdiutil",
    )?;
    let mut guard = DmgMountGuard { tools, mountpoint: mountpoint.clone(), mounted: true };
    copy_mounted_tree_no_symlinks(asset_name, &mountpoint, &mountpoint, stage_dir, violations)?;
    guard.mounted = false;
    detach_dmg_mount(tools, &mountpoint)
}

fn copy_mounted_tree_no_symlinks(
    asset_name: &str,
    mount_root: &Path,
    current_dir: &Path,
    dest_root: &Path,
    violations: &mut Vec<String>,
) -> Result<(), String> {
    walk_tree_entries(current_dir, &mut |path, meta| {
        let rel = path.strip_prefix(mount_root).map_err(|e| format!("strip mount prefix {}: {e}", path.display()))?;
        let rel_norm = rel.to_string_lossy().replace('\\', "/");
        if meta.file_type().is_symlink() {
            scan_symlink_entry(asset_name, &rel_norm, path, violations)?;
        } else if meta.is_dir() {
            std::fs::create_dir_all(dest_root.join(rel)).map_err(|e| format!("mkdir `{asset_name}!{rel_norm}`: {e}"))?;
        } else if meta.is_file() {
            let dst = dest_root.join(rel);
            if let Some(parent) = dst.parent() {
                std::fs::create_dir_all(parent).map_err(|e| format!("mkdir parent `{asset_name}!{rel_norm}`: {e}"))?;
            }
            let bytes = read_non_symlink_regular_bytes(path, MAX_MOUNTED_FILE_BYTES, &format!("{asset_name}!{rel_norm}"))?;
            write_staged_file(&dst, &bytes).map_err(|e| format!("stage mounted `{asset_name}!{rel_norm}`: {e}"))?;
        }
        Ok(meta.is_dir())
    })
}

pub(super) fn strip_windows_verbatim_prefix(path: &Path) -> PathBuf {
    match path.to_str() {
        Some(raw) if raw.starts_with(r"\\?\UNC\") => PathBuf::from(format!(r"\\{}", raw.trim_start_matches(r"\\?\UNC\"))),
        Some(raw) if raw.starts_with(r"\\?\") => PathBuf::from(raw.trim_start_matches(r"\\?\")),
        _ => path.to_path_buf(),
    }
}

pub(crate) fn absolute_tool_path(path: &Path) -> Result<PathBuf, String> {
    if path.as_os_str().is_empty() {
        return Err(String::from("cannot resolve empty tool path"));
    }
    Ok(strip_windows_verbatim_prefix(&std::path::absolute(path).map_err(|e| format!("resolve absolute path `{}`: {e}", path.display()))?))
}

pub(super) fn unpack_msi(tools: &ToolConfig, asset_name: &str, msi_path: &Path, stage_dir: &Path) -> Result<(), String> {
    if !tools.allow_msi {
        return Err(format!("`{asset_name}`: cannot unpack Windows `.msi` installer on non-Windows host (run `release-scan` on Windows)"));
    }
    let (abs_msi, abs_stage) = (absolute_tool_path(msi_path)?, absolute_tool_path(stage_dir)?);
    let (msi_s, target_arg) = (abs_msi.to_string_lossy(), format!("TARGETDIR={}", abs_stage.to_string_lossy()));
    run_checked_tool(
        tools,
        &tools.msiexec_bin,
        &["/a", msi_s.as_ref(), "/qn", target_arg.as_str()],
        asset_name,
        "extract `.msi` administratively via `msiexec /a`",
    )?;
    let admin_stub = abs_stage.join(asset_name);
    if admin_stub.is_file() {
        let _ = std::fs::remove_file(&admin_stub);
    }
    Ok(())
}

fn run_checked_tool(tools: &ToolConfig, program: &str, args: &[&str], asset_name: &str, purpose: &str) -> Result<Vec<u8>, String> {
    match build_cmd(tools, program).args(args).run() {
        Ok(out) if out.success => Ok(out.stdout),
        Ok(out) => {
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_owned();
            let detail = if !stderr.is_empty() { stderr } else { String::from_utf8_lossy(&out.stdout).trim().to_owned() };
            Err(format!("`{asset_name}`: failed to {purpose} (`{program}` exited with {:?}: {detail})", out.status_code))
        }
        Err(PlatformError::ProgramNotFound { program: missing }) => {
            Err(format!("`{asset_name}`: required platform tool `{missing}` is unavailable to {purpose} (failing closed)"))
        }
        Err(err) => Err(format!("`{asset_name}`: failed to {purpose}: {err}")),
    }
}

fn build_cmd(tools: &ToolConfig, program: &str) -> ProcessCommand {
    let mut cmd = ProcessCommand::new(program)
        .env("LC_ALL", "C")
        .wall_timeout(SUBPROCESS_WALL_TIMEOUT)
        .idle_timeout(SUBPROCESS_IDLE_TIMEOUT)
        .max_output_bytes(SUBPROCESS_STREAM_CAP_BYTES);
    if let Some(path_val) = &tools.path_env {
        cmd = cmd.env("PATH", path_val);
    }
    cmd
}

pub(super) fn validate_verbose_archive_listing(asset_name: &str, listing: &str) -> Result<usize, String> {
    validate_listing_with_policy(asset_name, listing, false)
}

pub(super) fn validate_squashfs_listing(asset_name: &str, listing: &str) -> Result<usize, String> {
    validate_listing_with_policy(asset_name, listing, true)
}

fn is_unsquashfs_banner_line(line: &str) -> bool {
    let trimmed = line.trim();
    if trimmed.starts_with("Parallel unsquashfs:") || trimmed.starts_with("Filesystem on ") {
        return true;
    }
    if let Some((first, rest)) = trimmed.split_once(' ')
        && !first.is_empty()
        && first.bytes().all(|b| b.is_ascii_digit())
        && (rest.starts_with("inodes (") || rest.starts_with("inode ("))
    {
        return true;
    }
    false
}

fn validate_listing_with_policy(asset_name: &str, listing: &str, allow_squashfs_symlinks: bool) -> Result<usize, String> {
    let (mut seen_folded, mut total_entries, mut regular_files, mut total_bytes) = (BTreeSet::new(), 0usize, 0usize, 0u64);
    for line in listing.lines().map(|l| l.trim_end_matches('\r')).filter(|l| !l.trim().is_empty()) {
        if allow_squashfs_symlinks && is_unsquashfs_banner_line(line) {
            continue;
        }
        total_entries += 1;
        if total_entries > MAX_ARCHIVE_ENTRIES {
            return Err(format!("`{asset_name}`: archive entry count exceeds cap {MAX_ARCHIVE_ENTRIES}"));
        }
        let (is_regular, size_bytes, path) = parse_verbose_listing_entry(asset_name, line, allow_squashfs_symlinks)?;
        if size_bytes > MAX_ARCHIVE_ENTRY_BYTES {
            return Err(format!("`{asset_name}`: archive member `{path}` size {size_bytes} exceeds per-entry cap {MAX_ARCHIVE_ENTRY_BYTES}"));
        }
        total_bytes = total_bytes
            .checked_add(size_bytes)
            .filter(|&sum| sum <= MAX_ARCHIVE_UNCOMPRESSED_BYTES)
            .ok_or_else(|| format!("`{asset_name}`: archive aggregate uncompressed size exceeds cap {MAX_ARCHIVE_UNCOMPRESSED_BYTES}"))?;
        let norm = validate_safe_archive_member_path(asset_name, path)?.to_string_lossy().replace('\\', "/");
        if !norm.is_empty() && !seen_folded.insert(norm.to_ascii_lowercase()) {
            return Err(format!("`{asset_name}`: duplicate or case-colliding archive member path `{path}`"));
        }
        if is_regular {
            if norm.is_empty() {
                return Err(format!("`{asset_name}`: regular file archive member has empty normalized path `{path}`"));
            }
            regular_files += 1;
        }
    }
    if total_entries == 0 { Err(format!("`{asset_name}`: archive contains zero entries")) } else { Ok(regular_files) }
}

fn parse_verbose_listing_entry<'a>(asset_name: &str, line: &'a str, allow_symlinks: bool) -> Result<(bool, u64, &'a str), String> {
    let (b, mut tokens, mut i) = (line.as_bytes(), Vec::new(), 0usize);
    while i < b.len() {
        while b.get(i).is_some_and(u8::is_ascii_whitespace) {
            i += 1;
        }
        let s = i;
        while b.get(i).is_some_and(|c| !c.is_ascii_whitespace()) {
            i += 1;
        }
        if s < i
            && let Some(tok) = line.get(s..i)
        {
            tokens.push((s, tok));
        }
    }
    let Some((_, mode)) = tokens.first().copied() else { return Err(format!("`{asset_name}`: empty archive listing entry")) };
    let Some((&first_mode, rest_mode)) = mode.as_bytes().split_first() else {
        return Err(format!("`{asset_name}`: unexpected archive listing format `{line}`"));
    };
    if rest_mode.get(..9).is_none_or(|m| !m.iter().all(|c| matches!(c, b'r' | b'w' | b'x' | b'-' | b's' | b'S' | b't' | b'T'))) {
        return Err(format!("`{asset_name}`: unexpected archive listing format `{line}`"));
    }
    let (is_regular, is_symlink) = match first_mode {
        b'-' => (true, false),
        b'd' => (false, false),
        b'l' if allow_symlinks => (false, true),
        b'l' => return Err(format!("`{asset_name}`: symbolic link archive member rejected: `{line}`")),
        b'h' => return Err(format!("`{asset_name}`: hard link archive member rejected: `{line}`")),
        _ => return Err(format!("`{asset_name}`: special/unsupported archive member rejected: `{line}`")),
    };
    let (sz, path_off) =
        locate_listing_path_anchor(&tokens).ok_or_else(|| format!("`{asset_name}`: cannot locate archive member path in listing `{line}`"))?;
    let rest = line.get(path_off..).ok_or_else(|| format!("`{asset_name}`: invalid path slice in `{line}`"))?;
    if is_symlink {
        let link_path = rest.split_once(" -> ").map_or(rest, |(lhs, _)| lhs);
        return Ok((false, sz, link_path));
    }
    for (needle, kind) in [(" -> ", "symbolic"), (" link to ", "hard")] {
        if rest.contains(needle) {
            return Err(format!("`{asset_name}`: {kind} link archive member rejected: `{line}`"));
        }
    }
    Ok((is_regular, sz, rest))
}

fn locate_listing_path_anchor(tokens: &[(usize, &str)]) -> Option<(u64, usize)> {
    const MONTHS: &str = "Jan Feb Mar Apr May Jun Jul Aug Sep Oct Nov Dec";
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let parse_sz = |t: &str| digits(t).then(|| t.parse::<u64>().ok()).flatten();
    let is_iso = |t: &str| {
        let Ok([y0, y1, y2, y3, b'-', m0, m1, b'-', d0, d1]) = <[u8; 10]>::try_from(t.as_bytes()) else { return false };
        [y0, y1, y2, y3, m0, m1, d0, d1].iter().all(u8::is_ascii_digit)
    };
    let is_ty = |t: &str| match t.as_bytes() {
        [_, _, _, _] => digits(t),
        [h0, h1, b':', m0, m1] => [h0, h1, m0, m1].iter().all(|b| b.is_ascii_digit()),
        [h0, h1, b':', m0, m1, b':', s0, s1] => [h0, h1, m0, m1, s0, s1].iter().all(|b| b.is_ascii_digit()),
        _ => false,
    };
    if let [_, t1, t2, t3, t4, t5, ..] = tokens
        && t1.1.contains('/')
        && let Some(sz) = parse_sz(t2.1)
        && is_iso(t3.1)
        && is_ty(t4.1)
    {
        return Some((sz, t5.0));
    }
    parse_sz(tokens.get(1)?.1)?;
    for idx in 5..tokens.len() {
        let Some(&(_, prev_tok)) = tokens.get(idx - 1) else { continue };
        let Some(sz) = parse_sz(prev_tok) else { continue };
        if let Some([t0, t1, t2, ..]) = tokens.get(idx..) {
            if is_iso(t0.1) && is_ty(t1.1) {
                return Some((sz, t2.0));
            }
            if let Some(t3) = tokens.get(idx + 3)
                && MONTHS.split_ascii_whitespace().any(|m| m == t0.1)
                && digits(t1.1)
                && is_ty(t2.1)
            {
                return Some((sz, t3.0));
            }
        }
    }
    None
}

pub(super) fn validate_safe_archive_member_path(asset_name: &str, raw_entry: &str) -> Result<PathBuf, String> {
    if raw_entry.contains(['\0', '\\']) || raw_entry.starts_with('/') {
        return Err(format!("`{asset_name}`: unsafe archive member path `{raw_entry}`"));
    }
    let trimmed = raw_entry.strip_prefix("./").unwrap_or(raw_entry).trim_end_matches('/');
    if trimmed.is_empty() || trimmed == "." {
        return Ok(PathBuf::new());
    }
    let mut out = PathBuf::new();
    for (idx, comp) in Path::new(trimmed).components().enumerate() {
        match comp {
            Component::Normal(seg) => {
                let s = seg.to_string_lossy();
                if s == ".." || (idx == 0 && s.contains(':')) {
                    return Err(format!("`{asset_name}`: unsafe archive member path `{raw_entry}`"));
                }
                out.push(seg);
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(format!("`{asset_name}`: path traversal in archive member `{raw_entry}`"));
            }
        }
    }
    Ok(out)
}
