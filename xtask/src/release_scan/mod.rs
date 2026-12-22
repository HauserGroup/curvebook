//! `cargo xtask release-scan`: unpack Beta/1.0 release assets in isolated temporary trees via
//! `curvebook-platform` bounded subprocesses, verify `SHA256SUMS.txt` parity, and run the
//! `brands`, `cleanroom`, and `assets` distribution scanners over every unpacked container (`R0.26`).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::scan_util::{ScratchDir, ensure_non_symlink_regular_file, has_ext_ci, read_dir_paths_sorted, read_non_symlink_regular_bytes};
use crate::zip_read::ZipLimits;
use curvebook_platform::write_atomic;

mod dist_visitor;
#[cfg(test)]
mod tests;
mod unpack;
mod validate;

use dist_visitor::scan_unpacked_tree;
#[cfg(any(feature = "docs-site", test))]
pub(crate) use dist_visitor::{CombinedDistConfig, scan_dist_tree_combined};
#[cfg(test)]
pub(crate) use unpack::{absolute_tool_path, find_squashfs_offset};
#[cfg(test)]
use unpack::{strip_windows_verbatim_prefix, validate_safe_archive_member_path, validate_verbose_archive_listing};
use unpack::{unpack_appimage, unpack_dmg, unpack_msi, unpack_tarball, unpack_zip};
#[cfg(test)]
use validate::is_valid_cyclonedx_serial_number;
use validate::{filename_sbom_version, validate_cyclonedx_sbom_json, validate_unpacked_mcpb};

const MAX_REPORT_JSON_BYTES: usize = 16 * 1024 * 1024;
const MAX_CHECKSUMS_BYTES: usize = 4 * 1024 * 1024;
const MAX_COMPLIANCE_TEXT_BYTES: usize = 32 * 1024 * 1024;
const MAX_CONTAINER_FILE_BYTES: usize = 1024 * 1024 * 1024;
const MAX_APPIMAGE_RUNTIME_SCAN_BYTES: usize = 32 * 1024 * 1024;
const MAX_MOUNTED_FILE_BYTES: usize = 512 * 1024 * 1024;
const USAGE: &str = "usage: cargo xtask release-scan [--require-checksums | --no-checksums] [--expect-beta-set <version>] [--cross-os-reports <dir>] [--report <json-out>] <assets-dir>";
const CHECKSUMS_FILE: &str = "SHA256SUMS.txt";
const LICENSES_HTML_FILE: &str = "THIRD-PARTY-LICENSES.html";
const SBOM_EXT: &str = ".cdx.json";
const SUBPROCESS_WALL_TIMEOUT: Duration = Duration::from_secs(180);
const SUBPROCESS_IDLE_TIMEOUT: Duration = Duration::from_secs(60);
const SUBPROCESS_STREAM_CAP_BYTES: usize = 64 * 1024 * 1024;
const MAX_ARCHIVE_ENTRIES: usize = 16_384;
const MAX_ARCHIVE_UNCOMPRESSED_BYTES: u64 = 1024 * 1024 * 1024;
const MAX_ARCHIVE_ENTRY_BYTES: u64 = 512 * 1024 * 1024;
const RELEASE_ZIP_LIMITS: ZipLimits =
    ZipLimits { max_entries: 16_384, max_total_uncompressed_bytes: 1024 * 1024 * 1024, max_entry_uncompressed_bytes: 512 * 1024 * 1024 };

#[cfg(unix)]
const SAFE_TOOL_PATH: &str = "/usr/bin:/bin:/usr/sbin:/sbin:/usr/local/bin:/opt/homebrew/bin";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ChecksumMode {
    Required,
    Disabled,
}

#[derive(Debug, Clone)]
pub(crate) struct ScanOptions {
    pub assets_dir: PathBuf,
    pub checksum_mode: ChecksumMode,
    pub report_path: Option<PathBuf>,
    pub expect_beta_set: Option<String>,
    pub cross_os_reports_dir: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AssetKind {
    Checksums,
    HtmlCompliance,
    Sbom,
    Zip,
    Mcpb,
    TarGz,
    AppImage,
    Dmg,
    Msi,
}

impl AssetKind {
    const fn label(self) -> &'static str {
        match self {
            Self::Checksums => "checksums",
            Self::HtmlCompliance => "html",
            Self::Sbom => "sbom",
            Self::Zip => "zip",
            Self::Mcpb => "mcpb",
            Self::TarGz => "tar.gz",
            Self::AppImage => "AppImage",
            Self::Dmg => "dmg",
            Self::Msi => "msi",
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct ScannedAssetRecord {
    pub name: String,
    pub kind: &'static str,
    pub size_bytes: u64,
    pub sha256: String,
    pub unpacked_files: usize,
    pub nested_archive_entries: usize,
    pub checked_assets: usize,
}

#[derive(Debug, Clone)]
pub(crate) struct ReleaseScanReport {
    pub ok: bool,
    pub host_os: String,
    pub checksum_verified: bool,
    pub asset_count: usize,
    pub total_unpacked_files: usize,
    pub total_nested_archive_entries: usize,
    pub total_checked_assets: usize,
    pub assets: Vec<ScannedAssetRecord>,
}

impl ReleaseScanReport {
    fn to_json_value(&self) -> serde_json::Value {
        let items: Vec<_> = self
            .assets
            .iter()
            .map(|a| {
                serde_json::json!({
                    "name": a.name, "kind": a.kind, "size_bytes": a.size_bytes, "sha256": a.sha256,
                    "unpacked_files": a.unpacked_files, "nested_archive_entries": a.nested_archive_entries, "checked_assets": a.checked_assets,
                })
            })
            .collect();
        serde_json::json!({
            "ok": self.ok, "host_os": self.host_os, "checksum_verified": self.checksum_verified, "asset_count": self.asset_count,
            "total_unpacked_files": self.total_unpacked_files, "total_nested_archive_entries": self.total_nested_archive_entries,
            "total_checked_assets": self.total_checked_assets, "assets": items,
        })
    }
}

#[derive(Debug, Clone)]
pub(crate) struct ToolConfig {
    pub path_env: Option<String>,
    pub tar_bin: String,
    pub bsdtar_bin: String,
    pub unsquashfs_bin: String,
    pub hdiutil_bin: String,
    pub msiexec_bin: String,
    pub allow_dmg: bool,
    pub allow_msi: bool,
}

impl Default for ToolConfig {
    fn default() -> Self {
        Self {
            #[cfg(unix)]
            path_env: Some(String::from(SAFE_TOOL_PATH)),
            #[cfg(not(unix))]
            path_env: None,
            tar_bin: String::from("tar"),
            bsdtar_bin: String::from("bsdtar"),
            unsquashfs_bin: String::from("unsquashfs"),
            hdiutil_bin: String::from("/usr/bin/hdiutil"),
            msiexec_bin: String::from("msiexec"),
            allow_dmg: cfg!(target_os = "macos"),
            allow_msi: cfg!(windows),
        }
    }
}

impl ToolConfig {
    fn from_env() -> Self {
        let mut tools = Self::default();
        if let Some(msiexec) = std::env::var_os("CURVEBOOK_RELEASE_SCAN_MSIEXEC").filter(|v| !v.is_empty()) {
            (tools.msiexec_bin, tools.allow_msi) = (msiexec.to_string_lossy().into_owned(), true);
        }
        tools
    }
}

pub fn run(root: &Path, args: &[String]) -> Result<(), String> {
    if matches!(args.first().map(String::as_str), Some("-h" | "--help" | "help")) {
        println!("{USAGE}");
        return Ok(());
    }
    let options = parse_args(args)?;
    let report = scan_release_dir_with_tools(root, &options, &ToolConfig::from_env())?;
    if let Some(report_path) = &options.report_path {
        if let Some(parent) = report_path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent).map_err(|e| format!("create report directory {}: {e}", parent.display()))?;
        }
        let mut json = serde_json::to_vec_pretty(&report.to_json_value()).map_err(|e| format!("serialize release-scan report: {e}"))?;
        json.push(b'\n');
        write_atomic(report_path, &json).map_err(|e| format!("write report {}: {e}", report_path.display()))?;
    }
    println!(
        "release-scan: verified {} asset(s) in {} ({} unpacked files, {} nested archive entries, {} packaged assets, checksums={}): 0 violations",
        report.asset_count,
        options.assets_dir.display(),
        report.total_unpacked_files,
        report.total_nested_archive_entries,
        report.total_checked_assets,
        if report.checksum_verified { "verified" } else { "skipped" }
    );
    Ok(())
}

fn parse_args(args: &[String]) -> Result<ScanOptions, String> {
    let (mut assets_dir, mut report_path, mut expect_beta_set, mut cross_os_reports_dir) = (None, None, None, None);
    let (mut saw_require, mut saw_no_checksums, mut it) = (false, false, args.iter());
    let set_uniq = |slot: &mut Option<PathBuf>, flag: &str, v: Option<&String>| {
        let val = v.ok_or_else(|| format!("missing value after `{flag}`\n\n{USAGE}"))?;
        if val.trim().is_empty() || val.starts_with('-') {
            return Err(format!("invalid value `{val}` after `{flag}`\n\n{USAGE}"));
        }
        if slot.replace(PathBuf::from(val)).is_some() { Err(format!("duplicate `{flag}` argument\n\n{USAGE}")) } else { Ok(()) }
    };
    while let Some(arg) = it.next().map(String::as_str) {
        match arg {
            "--require-checksums" => saw_require = true,
            "--no-checksums" => saw_no_checksums = true,
            "--report" => set_uniq(&mut report_path, "--report", it.next())?,
            "--cross-os-reports" => set_uniq(&mut cross_os_reports_dir, "--cross-os-reports", it.next())?,
            "--expect-beta-set" => {
                let raw = it.next().ok_or_else(|| format!("missing value after `--expect-beta-set`\n\n{USAGE}"))?;
                if expect_beta_set.replace(normalize_release_version(raw)?).is_some() {
                    return Err(format!("duplicate `--expect-beta-set` argument\n\n{USAGE}"));
                }
            }
            other if other.starts_with('-') => return Err(format!("unknown release-scan flag `{other}`\n\n{USAGE}")),
            positional if assets_dir.replace(PathBuf::from(positional)).is_some() => {
                return Err(format!("unexpected extra argument `{positional}`\n\n{USAGE}"));
            }
            _ => {}
        }
    }
    if saw_require && saw_no_checksums {
        return Err(format!("cannot combine `--require-checksums` and `--no-checksums`\n\n{USAGE}"));
    }
    if expect_beta_set.is_some() && saw_no_checksums {
        return Err(format!("`--expect-beta-set` requires `{CHECKSUMS_FILE}` verification (cannot combine with `--no-checksums`)\n\n{USAGE}"));
    }
    Ok(ScanOptions {
        assets_dir: assets_dir.ok_or_else(|| USAGE.to_owned())?,
        checksum_mode: if saw_no_checksums { ChecksumMode::Disabled } else { ChecksumMode::Required },
        report_path,
        expect_beta_set,
        cross_os_reports_dir,
    })
}

pub(crate) fn normalize_release_version(raw: &str) -> Result<String, String> {
    let ver = raw.trim().strip_prefix('v').unwrap_or(raw.trim());
    semver::Version::parse(ver).map_err(|err| format!("invalid release version `{raw}` for `--expect-beta-set`: {err}"))?;
    Ok(ver.to_owned())
}

#[must_use]
pub(crate) fn expected_beta_asset_names(version: &str) -> Vec<String> {
    [
        format!("curvebook-{version}-macos-universal.dmg"),
        format!("curvebook-{version}-macos-universal.mcpb"),
        format!("curvebook-{version}-windows-x64.msi"),
        format!("curvebook-{version}-windows-x64.mcpb"),
        format!("curvebook-{version}-windows-arm64.msi"),
        format!("curvebook-{version}-windows-arm64.mcpb"),
        format!("curvebook-{version}-linux-x86_64.tar.gz"),
        format!("curvebook-{version}-linux-x86_64.mcpb"),
        format!("curvebook-{version}-linux-aarch64.tar.gz"),
        format!("curvebook-{version}-linux-aarch64.mcpb"),
        format!("curvebook-{version}-freebsd-x86_64.tar.gz"),
        format!("curvebook-{version}{SBOM_EXT}"),
        String::from(LICENSES_HTML_FILE),
        String::from(CHECKSUMS_FILE),
    ]
    .into()
}

fn verify_expected_beta_set(assets_dir: &Path, version: &str, actual_names: &[String]) -> Result<(), String> {
    let (expected, actual): (BTreeSet<String>, BTreeSet<String>) =
        (expected_beta_asset_names(version).into_iter().collect(), actual_names.iter().cloned().collect());
    let (missing, extra): (Vec<_>, Vec<_>) =
        (expected.difference(&actual).map(String::as_str).collect(), actual.difference(&expected).map(String::as_str).collect());
    if missing.is_empty() && extra.is_empty() {
        return Ok(());
    }
    let mut parts = Vec::new();
    if !missing.is_empty() {
        parts.push(format!("missing expected file(s): {}", missing.join(", ")));
    }
    if !extra.is_empty() {
        parts.push(format!("unexpected extra file(s): {}", extra.join(", ")));
    }
    Err(format!("Beta release asset set check failed for `{version}` in `{}` ({})", assets_dir.display(), parts.join("; ")))
}

struct CrossOsRecord {
    host_os: String,
    kind: String,
    rec: ScannedAssetRecord,
}

#[derive(Default)]
struct CrossOsReportCatalog(Vec<CrossOsRecord>);

impl CrossOsReportCatalog {
    fn load(dir: &Path) -> Result<Self, String> {
        if !std::fs::symlink_metadata(dir).map_err(|e| format!("stat `--cross-os-reports` dir `{}`: {e}", dir.display()))?.is_dir() {
            return Err(format!("`--cross-os-reports` path `{}` is not a directory", dir.display()));
        }
        let paths: Vec<_> = read_dir_paths_sorted(dir)?.into_iter().filter(|p| p.is_file() && has_ext_ci(p, &["json"])).collect();
        if paths.is_empty() {
            return Err(format!("`--cross-os-reports` directory `{}` contains no `.json` reports", dir.display()));
        }
        let mut records = Vec::new();
        for path in paths {
            parse_cross_os_report_file(&path, &mut records)?;
        }
        Ok(Self(records))
    }

    fn match_native_asset(&self, expected_host_os: &str, item: &DiscoveredAsset) -> Option<ScannedAssetRecord> {
        self.0
            .iter()
            .find(|r| {
                r.host_os == expected_host_os
                    && r.rec.name == item.name
                    && r.kind == item.kind.label()
                    && r.rec.size_bytes == item.size_bytes
                    && r.rec.sha256 == item.sha256
                    && r.rec.unpacked_files > 0
            })
            .map(|r| ScannedAssetRecord { kind: item.kind.label(), ..r.rec.clone() })
    }
}

fn parse_cross_os_report_file(path: &Path, out: &mut Vec<CrossOsRecord>) -> Result<(), String> {
    let p = path.display();
    let raw = String::from_utf8(read_non_symlink_regular_bytes(path, MAX_REPORT_JSON_BYTES, "cross-OS report")?)
        .map_err(|_| format!("cross-OS report `{p}` is not valid UTF-8"))?;
    let val: serde_json::Value = serde_json::from_str(&raw).map_err(|e| format!("parse report `{p}`: {e}"))?;
    if val.get("ok").and_then(serde_json::Value::as_bool) != Some(true) {
        return Err(format!("cross-OS report `{p}` is not marked `ok: true`"));
    }
    let host_os = val
        .get("host_os")
        .and_then(serde_json::Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("cross-OS report `{p}` missing `host_os`"))?;
    let assets = val.get("assets").and_then(serde_json::Value::as_array).ok_or_else(|| format!("cross-OS report `{p}` missing `assets` array"))?;
    for e in assets {
        let name =
            e.get("name").and_then(serde_json::Value::as_str).ok_or_else(|| format!("cross-OS report `{p}` has asset entry missing `name`"))?;
        let req_s = |k| e.get(k).and_then(serde_json::Value::as_str).ok_or_else(|| format!("cross-OS report `{p}` asset `{name}` missing `{k}`"));
        let req_u = |k| e.get(k).and_then(serde_json::Value::as_u64).ok_or_else(|| format!("cross-OS report `{p}` asset `{name}` missing `{k}`"));
        let opt_z = |k| usize::try_from(e.get(k).and_then(serde_json::Value::as_u64).unwrap_or(0)).unwrap_or(usize::MAX);
        out.push(CrossOsRecord {
            host_os: host_os.to_owned(),
            kind: req_s("kind")?.to_owned(),
            rec: ScannedAssetRecord {
                name: name.to_owned(),
                kind: "",
                size_bytes: req_u("size_bytes")?,
                sha256: req_s("sha256")?.to_ascii_lowercase(),
                unpacked_files: usize::try_from(req_u("unpacked_files")?).unwrap_or(usize::MAX),
                nested_archive_entries: opt_z("nested_archive_entries"),
                checked_assets: opt_z("checked_assets"),
            },
        });
    }
    Ok(())
}

struct DiscoveredAsset {
    name: String,
    path: PathBuf,
    kind: AssetKind,
    size_bytes: u64,
    sha256: String,
}

pub(crate) fn scan_release_dir_with_tools(root: &Path, options: &ScanOptions, tools: &ToolConfig) -> Result<ReleaseScanReport, String> {
    if !std::fs::symlink_metadata(&options.assets_dir).map_err(|e| format!("stat `{}`: {e}", options.assets_dir.display()))?.is_dir() {
        return Err(format!("release-scan target `{}` is not a directory", options.assets_dir.display()));
    }
    let discovered = discover_release_assets(&options.assets_dir, options.expect_beta_set.as_deref())?;
    let checksum_verified = options.checksum_mode == ChecksumMode::Required;
    if checksum_verified {
        verify_checksum_manifest(&options.assets_dir, &discovered)?;
    }
    let cross_os_reports = options.cross_os_reports_dir.as_deref().map(CrossOsReportCatalog::load).transpose()?;
    let asset_catalog = crate::assets::load_repo_asset_catalog(root)?;
    let workspace_version = std::fs::read_to_string(root.join("Cargo.toml")).ok().and_then(|t| crate::version::read_workspace_version(&t).ok());
    let scratch = ScratchDir::new("cb-release-scan", "batch")?;
    let (mut records, mut violations) = (Vec::with_capacity(discovered.len()), Vec::new());
    let ctx = AssetScanContext {
        asset_catalog: &asset_catalog,
        tools,
        cross_os_reports: cross_os_reports.as_ref(),
        expected_beta_version: options.expect_beta_set.as_deref(),
        workspace_version: workspace_version.as_deref(),
    };
    for (idx, item) in discovered.iter().enumerate() {
        violations.extend(
            crate::brands::scan_dist_label(&item.name, &item.name)
                .into_iter()
                .map(|h| format!("{}:{}: [brands] filename mentions `{}`", h.path, h.line, h.brand)),
        );
        let item_scratch = scratch.path().join(format!("item-{idx}"));
        std::fs::create_dir_all(&item_scratch).map_err(|e| format!("create staging dir for `{}`: {e}", item.name))?;
        records.push(scan_single_asset(&ctx, item, &item_scratch, &mut violations)?);
    }
    if !violations.is_empty() {
        return Err(format!("release-scan found {} violation(s):\n  {}", violations.len(), violations.join("\n  ")));
    }
    Ok(ReleaseScanReport {
        ok: true,
        host_os: std::env::consts::OS.to_owned(),
        checksum_verified,
        asset_count: records.len(),
        total_unpacked_files: checked_sum_usize(records.iter().map(|r| r.unpacked_files), "total_unpacked_files")?,
        total_nested_archive_entries: checked_sum_usize(records.iter().map(|r| r.nested_archive_entries), "total_nested_archive_entries")?,
        total_checked_assets: checked_sum_usize(records.iter().map(|r| r.checked_assets), "total_checked_assets")?,
        assets: records,
    })
}

fn checked_sum_usize(mut iter: impl Iterator<Item = usize>, field: &str) -> Result<usize, String> {
    iter.try_fold(0usize, usize::checked_add).ok_or_else(|| format!("release-scan report integer overflow while summing `{field}`"))
}

fn discover_release_assets(assets_dir: &Path, expect_beta_set: Option<&str>) -> Result<Vec<DiscoveredAsset>, String> {
    let paths = read_dir_paths_sorted(assets_dir)?;
    if paths.is_empty() {
        return Err(format!("release assets directory `{}` is empty", assets_dir.display()));
    }
    let mut raw_entries = Vec::with_capacity(paths.len());
    for path in paths {
        let name =
            path.file_name().and_then(|n| n.to_str()).ok_or_else(|| format!("non-UTF-8 asset filename under `{}`", assets_dir.display()))?.to_owned();
        let meta = std::fs::symlink_metadata(&path).map_err(|e| format!("stat `{}`: {e}", path.display()))?;
        let bad = if meta.file_type().is_symlink() {
            Some("symlinks are forbidden in release assets directory")
        } else if meta.is_dir() {
            Some("unexpected subdirectory in flat release assets directory")
        } else if !meta.is_file() {
            Some("non-regular file is forbidden in release assets directory")
        } else {
            (meta.len() == 0).then_some("release asset is empty (0 bytes)")
        };
        if let Some(reason) = bad {
            return Err(format!("`{name}`: {reason}"));
        }
        raw_entries.push((name, path, meta.len()));
    }
    if let Some(beta_ver) = expect_beta_set {
        let names: Vec<String> = raw_entries.iter().map(|(n, _, _)| n.clone()).collect();
        verify_expected_beta_set(assets_dir, beta_ver, &names)?;
    }
    let (mut out, mut non_checksum) = (Vec::with_capacity(raw_entries.len()), 0usize);
    for (name, path, size_bytes) in raw_entries {
        let kind = classify_asset_name(&name)?;
        non_checksum += usize::from(kind != AssetKind::Checksums);
        out.push(DiscoveredAsset { name, sha256: sha256_file_hex(&path)?, path, kind, size_bytes });
    }
    if non_checksum == 0 {
        Err(format!("release assets directory `{}` contains no release packages beyond `{CHECKSUMS_FILE}`", assets_dir.display()))
    } else {
        Ok(out)
    }
}

fn classify_asset_name(name: &str) -> Result<AssetKind, String> {
    if name == CHECKSUMS_FILE {
        return Ok(AssetKind::Checksums);
    }
    if name == LICENSES_HTML_FILE {
        return Ok(AssetKind::HtmlCompliance);
    }
    let lower = name.to_ascii_lowercase();
    [
        (SBOM_EXT, AssetKind::Sbom),
        (".tar.gz", AssetKind::TarGz),
        (".tgz", AssetKind::TarGz),
        (".zip", AssetKind::Zip),
        (".mcpb", AssetKind::Mcpb),
        (".appimage", AssetKind::AppImage),
        (".dmg", AssetKind::Dmg),
        (".msi", AssetKind::Msi),
    ]
    .into_iter()
    .find_map(|(s, k)| lower.ends_with(s).then_some(k))
    .ok_or_else(|| format!("unsupported or unknown release asset format `{name}` (failing closed)"))
}

fn verify_checksum_manifest(assets_dir: &Path, discovered: &[DiscoveredAsset]) -> Result<(), String> {
    let raw_bytes = read_non_symlink_regular_bytes(&assets_dir.join(CHECKSUMS_FILE), MAX_CHECKSUMS_BYTES, CHECKSUMS_FILE)
        .map_err(|e| format!("missing or unreadable `{CHECKSUMS_FILE}` in `{}`: {e}", assets_dir.display()))?;
    let expected =
        parse_sha256sums(&String::from_utf8(raw_bytes).map_err(|_| format!("`{CHECKSUMS_FILE}` in `{}` is not valid UTF-8", assets_dir.display()))?)?;
    let actual: BTreeMap<&str, &str> =
        discovered.iter().filter(|i| i.kind != AssetKind::Checksums).map(|i| (i.name.as_str(), i.sha256.as_str())).collect();
    let mut errors = Vec::new();
    for (name, actual_hex) in &actual {
        match expected.get(*name) {
            None => errors.push(format!("`{name}` is present on disk but missing from `{CHECKSUMS_FILE}`")),
            Some(exp_hex) if exp_hex != actual_hex => {
                errors.push(format!("`{name}` SHA-256 mismatch: `{CHECKSUMS_FILE}` has {exp_hex}, computed {actual_hex}"))
            }
            Some(_) => {}
        }
    }
    errors.extend(
        expected
            .keys()
            .filter(|n| !actual.contains_key(n.as_str()))
            .map(|n| format!("`{CHECKSUMS_FILE}` lists `{n}`, which does not exist in `{}`", assets_dir.display())),
    );
    if errors.is_empty() {
        Ok(())
    } else {
        Err(format!("`{CHECKSUMS_FILE}` verification failed ({} error(s)):\n  {}", errors.len(), errors.join("\n  ")))
    }
}

fn parse_sha256sums(raw: &str) -> Result<BTreeMap<String, String>, String> {
    let mut entries = BTreeMap::new();
    for (idx, line) in raw.lines().enumerate() {
        let (line_no, trimmed) = (idx + 1, line.trim_end_matches('\r'));
        if trimmed.trim().is_empty() {
            continue;
        }
        let Some((digest_raw, rest)) = trimmed
            .get(..64)
            .filter(|d| d.bytes().all(|b| b.is_ascii_hexdigit()))
            .and_then(|d| trimmed.get(64..).and_then(|r| r.strip_prefix("  ").or_else(|| r.strip_prefix(" *"))).map(|f| (d, f)))
        else {
            return Err(format!("{CHECKSUMS_FILE}:{line_no}: invalid sha256sum line `{trimmed}`"));
        };
        if rest.is_empty() || rest == "." || rest == ".." || rest.contains(['/', '\\', '\0']) {
            return Err(format!("{CHECKSUMS_FILE}:{line_no}: unsafe or nested asset filename `{rest}`"));
        }
        if rest == CHECKSUMS_FILE {
            return Err(format!("{CHECKSUMS_FILE}:{line_no}: `{CHECKSUMS_FILE}` must not list itself"));
        }
        if entries.insert(rest.to_owned(), digest_raw.to_ascii_lowercase()).is_some() {
            return Err(format!("{CHECKSUMS_FILE}:{line_no}: duplicate entry for `{rest}`"));
        }
    }
    if entries.is_empty() { Err(format!("{CHECKSUMS_FILE} contains zero checksum entries")) } else { Ok(entries) }
}

struct AssetScanContext<'a> {
    asset_catalog: &'a crate::assets::RepoAssetCatalog,
    tools: &'a ToolConfig,
    cross_os_reports: Option<&'a CrossOsReportCatalog>,
    expected_beta_version: Option<&'a str>,
    workspace_version: Option<&'a str>,
}

fn scan_single_asset(
    ctx: &AssetScanContext<'_>,
    item: &DiscoveredAsset,
    item_scratch: &Path,
    violations: &mut Vec<String>,
) -> Result<ScannedAssetRecord, String> {
    if matches!(item.kind, AssetKind::Checksums | AssetKind::HtmlCompliance | AssetKind::Sbom) {
        let bytes = read_non_symlink_regular_bytes(&item.path, MAX_COMPLIANCE_TEXT_BYTES, &item.name)?;
        let text = std::str::from_utf8(&bytes).map_err(|e| format!("`{}` is not valid UTF-8: {e}", item.name))?;
        violations.extend(
            crate::brands::scan_compliance_text(&item.name, text).into_iter().map(|h| format!("{}:{}: [brands] `{}`", h.path, h.line, h.brand)),
        );
        violations.extend(
            crate::cleanroom::scan_compliance_bytes(&item.name, &bytes)
                .into_iter()
                .map(|h| format!("{}:{}: [cleanroom] matched `{}`", h.path, h.line, h.signature)),
        );
        if item.kind == AssetKind::Sbom {
            let exp = ctx.expected_beta_version.or_else(|| filename_sbom_version(&item.name)).or(ctx.workspace_version);
            if let Err(err) = validate_cyclonedx_sbom_json(&item.name, text, exp) {
                violations.push(format!("{}: [sbom] {err}", item.name));
            }
            let mut secret_hits = Vec::new();
            crate::secrets::scan_text(&item.name, text, &mut secret_hits);
            violations.extend(secret_hits.into_iter().map(|h| format!("{}:{}: [secrets] {}", h.location, h.line, h.kind)));
        }
        return Ok(ScannedAssetRecord {
            name: item.name.clone(),
            kind: item.kind.label(),
            size_bytes: item.size_bytes,
            sha256: item.sha256.clone(),
            unpacked_files: 1,
            nested_archive_entries: 0,
            checked_assets: 0,
        });
    }
    let cross_os_host = match item.kind {
        AssetKind::Dmg if !ctx.tools.allow_dmg => Some(("macos", "macOS")),
        AssetKind::Msi if !ctx.tools.allow_msi => Some(("windows", "Windows")),
        _ => None,
    };
    if let (Some((host_id, host_label)), Some(reports)) = (cross_os_host, ctx.cross_os_reports) {
        return reports.match_native_asset(host_id, item).ok_or_else(|| {
            format!(
                "`{}`: missing matching verified {host_label} native scan report (`host_os={host_id}`, exact size/sha256, `unpacked_files > 0`)",
                item.name
            )
        });
    }
    let stage_dir = item_scratch.join("unpacked");
    std::fs::create_dir_all(&stage_dir).map_err(|e| format!("create unpacked dir for `{}`: {e}", item.name))?;
    match item.kind {
        AssetKind::Zip => unpack_zip(&item.name, &item.path, &stage_dir)?,
        AssetKind::Mcpb => {
            unpack_zip(&item.name, &item.path, &stage_dir)?;
            let exp = ctx.expected_beta_version.or(ctx.workspace_version);
            validate_unpacked_mcpb(&item.name, &stage_dir, exp)?;
        }
        AssetKind::TarGz => unpack_tarball(ctx.tools, &item.name, &item.path, &stage_dir)?,
        AssetKind::AppImage => unpack_appimage(ctx.tools, &item.name, &item.path, &stage_dir, violations)?,
        AssetKind::Dmg => unpack_dmg(ctx.tools, &item.name, &item.path, item_scratch, &stage_dir, violations)?,
        AssetKind::Msi => unpack_msi(ctx.tools, &item.name, &item.path, &stage_dir)?,
        AssetKind::Checksums | AssetKind::HtmlCompliance | AssetKind::Sbom => {}
    }
    scan_unpacked_tree(ctx.asset_catalog, item, &stage_dir, violations)
}

fn read_prefix_bytes(path: &Path, count: usize) -> Result<Vec<u8>, String> {
    ensure_non_symlink_regular_file(path, &path.display().to_string())?;
    let mut buf = Vec::with_capacity(count);
    std::fs::File::open(path)
        .map_err(|e| format!("open `{}`: {e}", path.display()))?
        .take(count as u64)
        .read_to_end(&mut buf)
        .map_err(|e| format!("read `{}`: {e}", path.display()))?;
    Ok(buf)
}

fn sha256_file_hex(path: &Path) -> Result<String, String> {
    let (mut file, mut hasher, mut buf) = (
        std::fs::File::open(path).map_err(|e| format!("open `{}`: {e}", path.display()))?,
        curvebook_platform::sha256::Sha256::new(),
        vec![0u8; 64 * 1024],
    );
    loop {
        let n = file.read(&mut buf).map_err(|e| format!("read `{}`: {e}", path.display()))?;
        if n == 0 {
            break;
        }
        let chunk = buf.get(..n).ok_or_else(|| format!("read `{}` returned {n} > buffer size {}", path.display(), buf.len()))?;
        hasher.update(chunk);
    }
    let mut out = String::with_capacity(64);
    for b in hasher.finalize() {
        let _ = write!(out, "{b:02x}");
    }
    Ok(out)
}
