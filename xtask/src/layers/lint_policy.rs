//! Workspace lint-policy (`unsafe_code` / `string_slice` / `indexing_slicing`, `[lints] workspace = true`) and integration-test-binary checks.

use std::collections::BTreeSet;
use std::path::Path;

#[cfg(test)]
use super::sort_dedup_hygiene;
use super::{HygieneViolation, WorkspaceRsCache, push_hyg};
use crate::rust_lex::{CfgTestSubmoduleCache, find_matching_delim, is_ident_byte, is_word_at, skip_ws};
use crate::scan_util::{TomlEntry, TomlVal, has_ext_ci, is_real_dir, parse_toml_entries, read_dir_paths_sorted, rel_slash, walk_file_paths};

const SPECIAL_INTEGRATION_BINARIES: &[(&str, &str)] = &[
    ("crates/math", "nist_strd"),
    ("crates/stats", "nist_strd"),
    ("crates/fit", "nist_strd"),
    ("apps/curvebook", "control_loopback"),
    ("apps/curvebook", "desktop_host_loop"),
    ("crates/ui-os", "macos_clipboard_live"),
    ("crates/ui-egui", "install_fonts"),
    ("xtask", "docs_site"),
];

const LEGACY_INDEXING_ALLOWLIST: &[&str] = &[
    "crates/stats-core",
    "crates/stats-anova",
    "crates/stats-categorical",
    "crates/stats-power",
    "crates/stats-regression",
    "crates/stats-multivariate",
    "crates/stats-survival",
    "crates/stats",
    "crates/fit-models",
    "crates/fit",
    "crates/ui-egui",
    "crates/testkit",
    "tools/interop-corpus",
];
const DOC_SCREENSHOTS_REL: &str = "crates/ui-egui/examples/doc_screenshots.rs";

/// Ratcheted baseline of production source files that already carry
/// `#[allow(clippy::too_many_arguments)]`. Do not add new entries; remove entries as functions
/// are refactored to take parameter structs.
const ALLOWED_TOO_MANY_ARGS_BASELINE: &[&str] = &[
    "apps/curvebook/src/live_control/ui_dispatch.rs",
    "crates/engine/src/services/batch.rs",
    "crates/fit/src/solver/comparison.rs",
    "crates/fit/src/solver/datasets.rs",
    "crates/format-core/src/csv/import.rs",
    "crates/format-core/src/import_common.rs",
    "crates/pdf/src/writer/images.rs",
    "crates/pdf/src/writer/stream.rs",
    "crates/render/src/emf/text.rs",
    "crates/render/src/rasterizer/vello_backend.rs",
    "crates/stats-anova/src/reml/ar1.rs",
    "crates/stats-anova/src/reml_unstructured.rs",
    "crates/stats-regression/src/glm_ext/mod.rs",
    "crates/stats-regression/src/regression/linear.rs",
    "crates/stats-regression/src/regression/poisson.rs",
    "crates/stats/src/lognormal.rs",
    "crates/transform/src/import.rs",
    "crates/transform/src/ops/fraction_of_total.rs",
    "crates/transform/src/ops/row_stats.rs",
    "crates/transform/src/ops/select.rs",
    "crates/ui-egui/src/egui_shell/app_modals/helpers.rs",
    "crates/ui-egui/src/egui_shell/app_modals/import_dialogs.rs",
    "crates/ui-egui/src/egui_shell/app_modals/shell_actions.rs",
    "crates/ui-egui/src/egui_shell/control_bridge.rs",
    "crates/ui-egui/src/egui_shell/info_view.rs",
    "crates/ui-egui/src/egui_shell/inspect_bridge/snapshot.rs",
    "crates/ui-egui/src/egui_shell/leading_dock.rs",
    "crates/ui-egui/src/egui_shell/leading_dock/tree_rows.rs",
    "crates/ui-egui/src/egui_shell/manage_vars_modal.rs",
    "crates/ui-egui/src/egui_shell/results_view.rs",
    "crates/ui-egui/src/egui_shell/stats_modals/helpers.rs",
    "crates/ui-egui/src/egui_shell/top_chrome/icons.rs",
    "crates/ui-egui/src/egui_shell/top_chrome/tier2_buttons.rs",
    "crates/ui-egui/src/egui_shell/top_chrome/tier2_ribbon.rs",
    "crates/ui-kit/src/widgets/choices_tabs.rs",
    "crates/ui-kit/src/widgets/controls.rs",
    "crates/ui-kit/src/widgets/gallery.rs",
    "crates/ui-kit/src/widgets/mod.rs",
    "crates/ui-kit/src/widgets/modal_kit.rs",
    "crates/ui-kit/src/widgets/tooltips.rs",
    "crates/ui-egui/src/egui_shell/unit_spinners/mod.rs",
    "crates/ui-egui/src/egui_shell/widgets.rs",
    "crates/ui-egui/src/grid_view/navigation/input.rs",
    "crates/ui-kit/src/icons/svg_parser.rs",
];

fn is_banned_test_stem(stem: &str) -> bool {
    // Tibshirani, Walther & Hastie (2001) Gap statistic is a domain statistical method name, not a gap-fix module.
    if stem == "gap_statistic" {
        return false;
    }
    if matches!(stem, "audit" | "wave" | "rem" | "gap")
        || stem.starts_with("audit_")
        || stem.starts_with("wave_")
        || stem.starts_with("rem_")
        || stem.starts_with("gap_")
    {
        return true;
    }
    if let Some(after_r) = stem.strip_prefix('r')
        && let Some((digits, _)) = after_r.split_once('_')
        && !digits.is_empty()
        && digits.bytes().all(|b| b.is_ascii_digit())
    {
        return true;
    }
    if let Some(after_w) = stem.strip_prefix("wave")
        && let Some((digits, _)) = after_w.split_once('_')
        && !digits.is_empty()
        && digits.bytes().all(|b| b.is_ascii_digit())
    {
        return true;
    }
    false
}

fn check_banned_src_modules(root: &Path, pkg_rel: &str, cache: &mut WorkspaceRsCache, violations: &mut Vec<HygieneViolation>) {
    let prefix = format!("{pkg_rel}/src/");
    let src_rels: Vec<String> = cache.files.iter().filter(|rel| rel.starts_with(&prefix)).cloned().collect();
    for rel in src_rels {
        if let Some(stem) = Path::new(&rel).file_stem().and_then(|s| s.to_str())
            && is_banned_test_stem(stem)
        {
            push_hyg(
                violations,
                rel.clone(),
                1,
                "banned-src-module",
                "source file uses banned `rNN_`/`audit_`/`wave*`/`rem_`/`gap_` prefix; name modules after domain behaviour",
            );
        }
        let Some(file) = cache.get_mut(root, &rel) else { continue };
        let blanked = file.blanked();
        let bytes = blanked.as_bytes();
        let (mut i, mut line) = (0usize, 1usize);
        while let Some(&b) = bytes.get(i) {
            if b == b'\n' {
                line += 1;
                i += 1;
                continue;
            }
            if is_word_at(bytes, i, b"mod")
                && (i == 0
                    || (!matches!(i.checked_sub(1).and_then(|k| bytes.get(k)), Some(b'.' | b'#')) && !(i >= 2 && bytes.get(i - 2..i) == Some(b"::"))))
                && bytes.get(i + 3).is_some_and(u8::is_ascii_whitespace)
            {
                let mut p = i + 3;
                while let Some(&ws) = bytes.get(p) {
                    if !ws.is_ascii_whitespace() {
                        break;
                    }
                    line += usize::from(ws == b'\n');
                    p += 1;
                }
                let id_start = p;
                while bytes.get(p).is_some_and(|&c| is_ident_byte(c)) {
                    p += 1;
                }
                let mod_name = blanked.get(id_start..p).unwrap_or("");
                let mod_line = line;
                while let Some(&ws) = bytes.get(p) {
                    if !ws.is_ascii_whitespace() {
                        break;
                    }
                    line += usize::from(ws == b'\n');
                    p += 1;
                }
                if !mod_name.is_empty() && matches!(bytes.get(p), Some(b';' | b'{')) && is_banned_test_stem(mod_name) {
                    push_hyg(
                        violations,
                        rel.clone(),
                        mod_line,
                        "banned-src-module",
                        "module uses banned `rNN_`/`audit_`/`wave*`/`rem_`/`gap_` prefix; name modules after domain behaviour",
                    );
                }
                i = p;
                continue;
            }
            i += 1;
        }
    }
}

#[cfg(test)]
#[must_use]
pub fn check_integration_test_binaries(root: &Path) -> Vec<HygieneViolation> {
    let mut cache = WorkspaceRsCache::collect(root);
    let mut violations = Vec::new();
    check_integration_test_binaries_cached(root, &mut cache, &mut violations);
    sort_dedup_hygiene(&mut violations);
    violations
}

pub(super) fn check_integration_test_binaries_cached(root: &Path, cache: &mut WorkspaceRsCache, violations: &mut Vec<HygieneViolation>) {
    let mut pkg_dirs = Vec::new();
    for group in ["crates", "apps", "tools"] {
        let dir = root.join(group);
        if is_real_dir(&dir) {
            match read_dir_paths_sorted(&dir) {
                Ok(entries) => {
                    for n in entries.into_iter().filter(|p| is_real_dir(p)).filter_map(|p| p.file_name().and_then(|s| s.to_str()).map(str::to_owned))
                    {
                        pkg_dirs.push(format!("{group}/{n}"));
                    }
                }
                Err(_) => push_hyg(violations, group, 1, "io-error", "unreadable directory"),
            }
        }
    }
    if is_real_dir(&root.join("xtask")) {
        pkg_dirs.push(String::from("xtask"));
    }
    for pkg_rel in pkg_dirs {
        check_banned_src_modules(root, &pkg_rel, cache, violations);
        let tests_dir = root.join(&pkg_rel).join("tests");
        if !is_real_dir(&tests_dir) {
            continue;
        }
        let entries = match read_dir_paths_sorted(&tests_dir) {
            Ok(entries) => entries,
            Err(_) => {
                push_hyg(violations, format!("{pkg_rel}/tests"), 1, "io-error", "unreadable directory");
                continue;
            }
        };
        let is_special = |name: &str| {
            name.starts_with("r10_")
                || name.starts_with("human_wf_")
                || name.contains("perf")
                || SPECIAL_INTEGRATION_BINARIES.contains(&(pkg_rel.as_str(), name))
        };
        let mut general_bins = Vec::new();
        for entry in entries {
            let (Ok(meta), Some(fname)) = (std::fs::symlink_metadata(&entry), entry.file_name().and_then(|n| n.to_str())) else { continue };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_file()
                && let Some(stem) = fname.strip_suffix(".rs")
                && !is_special(stem)
            {
                general_bins.push((true, format!("{pkg_rel}/tests/{fname}")));
            } else if meta.is_dir() && entry.join("main.rs").is_file() && !is_special(fname) {
                general_bins.push((false, format!("{pkg_rel}/tests/{fname}/main.rs")));
            }
        }
        general_bins.sort();
        for (_, extra) in general_bins.into_iter().skip(1) {
            push_hyg(
                violations,
                extra,
                1,
                "test-binary-sprawl",
                "extra general integration test binary (add as a submodule of this crate's single integration suite)",
            );
        }

        let mut all_test_rs = Vec::new();
        if walk_file_paths(
            &tests_dir,
            &|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with('.')),
            &|p| has_ext_ci(p, &["rs"]),
            &mut all_test_rs,
        )
        .is_err()
        {
            push_hyg(violations, format!("{pkg_rel}/tests"), 1, "io-error", "unreadable directory");
        }
        for path in all_test_rs {
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else { continue };
            let Ok(rel) = rel_slash(root, &path) else { continue };
            if is_banned_test_stem(stem) {
                push_hyg(
                    violations,
                    rel,
                    1,
                    "banned-test-filename",
                    "test file uses banned `rNN_`/`audit_`/`wave*`/`rem_`/`gap_` prefix; name test modules after domain behaviour",
                );
            }
        }
    }
}

#[cfg(test)]
#[must_use]
pub fn check_lint_policy(root: &Path) -> Vec<HygieneViolation> {
    check_lint_policy_with_baselines(root, &[], &[])
}

#[cfg(test)]
#[must_use]
pub fn check_lint_policy_with_baseline(root: &Path, too_many_args_baseline: &[&str]) -> Vec<HygieneViolation> {
    check_lint_policy_with_baselines(root, too_many_args_baseline, &[])
}

#[cfg(test)]
#[must_use]
pub fn check_lint_policy_with_baselines(root: &Path, too_many_args_baseline: &[&str], legacy_indexing_allowlist: &[&str]) -> Vec<HygieneViolation> {
    let mut cache = WorkspaceRsCache::collect(root);
    let mut cfg_test_cache = CfgTestSubmoduleCache::default();
    let mut violations = cache.walk_violations.clone();
    check_lint_policy_cached_with_baselines(
        root,
        &mut cache,
        &mut cfg_test_cache,
        too_many_args_baseline,
        legacy_indexing_allowlist,
        &mut violations,
    );
    sort_dedup_hygiene(&mut violations);
    violations
}

pub(super) fn check_lint_policy_cached(
    root: &Path,
    cache: &mut WorkspaceRsCache,
    cfg_test_cache: &mut CfgTestSubmoduleCache,
    violations: &mut Vec<HygieneViolation>,
) {
    check_lint_policy_cached_with_baselines(root, cache, cfg_test_cache, ALLOWED_TOO_MANY_ARGS_BASELINE, LEGACY_INDEXING_ALLOWLIST, violations);
}

fn check_lint_policy_cached_with_baselines(
    root: &Path,
    cache: &mut WorkspaceRsCache,
    cfg_test_cache: &mut CfgTestSubmoduleCache,
    too_many_args_baseline: &[&str],
    legacy_indexing_allowlist: &[&str],
    violations: &mut Vec<HygieneViolation>,
) {
    let root_lints = std::fs::read_to_string(root.join("Cargo.toml")).map(|src| parse_toml_entries(&src)).unwrap_or_default();
    for (table, lint, level, pattern) in
        [("clippy", "string_slice", "deny", "string_slice = \"deny\""), ("rust", "unsafe_code", "forbid", "unsafe_code = \"forbid\"")]
    {
        if !root_lints.iter().any(
            |e| matches!(e, TomlEntry::Leaf { path, value, .. } if *path == ["workspace", "lints", table, lint] && value.as_str() == Some(level)),
        ) {
            push_hyg(violations, "Cargo.toml", 1, "lint-policy", pattern);
        }
    }
    if std::fs::symlink_metadata(root.join("xtask")).is_ok() {
        require_workspace_lints(root, "xtask", violations);
    }
    if std::fs::symlink_metadata(root.join("xtask/src/lib.rs")).is_ok() {
        require_doc_test_forbid_unsafe(root, "xtask/src/lib.rs", cache, violations);
    }
    if !legacy_indexing_allowlist.contains(&"xtask") {
        for rf in ["src/lib.rs", "src/main.rs"] {
            let rel = format!("xtask/{rf}");
            if std::fs::symlink_metadata(root.join(&rel)).is_ok() {
                require_indexing_slicing_deny(root, &rel, cache, violations);
            }
        }
    }
    for group in ["crates", "apps", "tools"] {
        let group_dir = root.join(group);
        let Ok(meta) = std::fs::symlink_metadata(&group_dir) else { continue };
        if meta.file_type().is_symlink() {
            push_hyg(violations, group, 1, "io-error", "symlinked directory");
            continue;
        }
        let entries = match read_dir_paths_sorted(&group_dir) {
            Ok(entries) => entries,
            Err(_) => {
                push_hyg(violations, group, 1, "io-error", "unreadable directory");
                continue;
            }
        };
        for path in entries {
            let (Some(dir_str), Ok(emeta)) = (path.file_name().and_then(|n| n.to_str()), std::fs::symlink_metadata(&path)) else { continue };
            let pkg_rel = format!("{group}/{dir_str}");
            if emeta.file_type().is_symlink() {
                push_hyg(violations, pkg_rel, 1, "io-error", "symlinked crate directory");
                continue;
            }
            if emeta.is_dir() {
                require_workspace_lints(root, &pkg_rel, violations);
                let lib_rel = format!("{pkg_rel}/src/lib.rs");
                if std::fs::symlink_metadata(root.join(&lib_rel)).is_ok() {
                    require_doc_test_forbid_unsafe(root, &lib_rel, cache, violations);
                }
            }
            if emeta.is_dir() && !legacy_indexing_allowlist.contains(&pkg_rel.as_str()) {
                for rf in ["src/lib.rs", "src/main.rs"] {
                    let rel = format!("{pkg_rel}/{rf}");
                    if std::fs::symlink_metadata(root.join(&rel)).is_ok() {
                        require_indexing_slicing_deny(root, &rel, cache, violations);
                    }
                }
            }
        }
    }
    if std::fs::symlink_metadata(root.join(DOC_SCREENSHOTS_REL)).is_ok() || root.join("crates/ui-egui").is_dir() {
        require_indexing_slicing_deny(root, DOC_SCREENSHOTS_REL, cache, violations);
    }
    let mut used_too_many_args_baseline: BTreeSet<String> = BTreeSet::new();
    let mut used_legacy_indexing: BTreeSet<&str> = BTreeSet::new();
    let files = cache.files.clone();
    for rel in files {
        let in_any = (rel.starts_with("crates/") || rel.starts_with("apps/") || rel.starts_with("tools/")) && rel.contains("/src/")
            || rel.starts_with("xtask/src/");
        if !in_any && rel != DOC_SCREENSHOTS_REL {
            continue;
        }
        let Some(file) = cache.get_mut(root, &rel) else {
            push_hyg(violations, rel, 1, "io-error", "unreadable source file");
            continue;
        };
        if let Some(m) = find_lint_escape(file.blanked(), "clippy::string_slice") {
            let line = file.src.lines().enumerate().find(|(_, l)| l.contains(m)).map_or(1, |(i, _)| i + 1);
            push_hyg(violations, rel.clone(), line, "lint-policy", "allow(clippy::string_slice)");
        }
        if in_any
            && let Some(m) = find_lint_escape(file.prod(), "clippy::too_many_arguments")
            && !cfg_test_cache.is_cfg_test_only_submodule(root, &rel)
        {
            if too_many_args_baseline.contains(&rel.as_str()) {
                used_too_many_args_baseline.insert(rel.clone());
            } else {
                let line = file.src.lines().enumerate().find(|(_, l)| l.contains(m)).map_or(1, |(i, _)| i + 1);
                push_hyg(violations, rel.clone(), line, "lint-policy", "allow(clippy::too_many_arguments)");
            }
        }
        let legacy_pkg = in_any.then(|| legacy_indexing_allowlist.iter().copied().find(|p| rel == *p || rel.starts_with(&format!("{p}/")))).flatten();
        if let Some(m) = find_lint_escape(file.prod(), "clippy::indexing_slicing") {
            if let Some(pkg) = legacy_pkg {
                used_legacy_indexing.insert(pkg);
            } else if in_any || rel == DOC_SCREENSHOTS_REL {
                let line = file.src.lines().enumerate().find(|(_, l)| l.contains(m)).map_or(1, |(i, _)| i + 1);
                push_hyg(violations, rel, line, "lint-policy", "allow(clippy::indexing_slicing)");
            }
        }
    }
    check_stale_too_many_args_baseline(cache, too_many_args_baseline, &used_too_many_args_baseline, violations);
    check_stale_legacy_indexing_allowlist(root, cache, legacy_indexing_allowlist, &used_legacy_indexing, violations);
}

fn check_stale_too_many_args_baseline(
    cache: &WorkspaceRsCache,
    too_many_args_baseline: &[&str],
    used: &BTreeSet<String>,
    violations: &mut Vec<HygieneViolation>,
) {
    for &entry in too_many_args_baseline {
        if cache.files.binary_search_by(|f| f.as_str().cmp(entry)).is_err() {
            push_hyg(violations, entry, 1, "stale-baseline", "ALLOWED_TOO_MANY_ARGS_BASELINE entry no longer exists; remove it");
        } else if !used.contains(entry) {
            push_hyg(
                violations,
                entry,
                1,
                "stale-baseline",
                "ALLOWED_TOO_MANY_ARGS_BASELINE entry no longer carries allow(clippy::too_many_arguments); remove it",
            );
        }
    }
}

fn check_stale_legacy_indexing_allowlist(
    root: &Path,
    cache: &mut WorkspaceRsCache,
    legacy_indexing_allowlist: &[&str],
    used_legacy_indexing: &BTreeSet<&str>,
    violations: &mut Vec<HygieneViolation>,
) {
    for &pkg_rel in legacy_indexing_allowlist {
        let pkg_dir = root.join(pkg_rel);
        let meta = std::fs::symlink_metadata(&pkg_dir);
        if meta.as_ref().is_ok_and(|m| m.file_type().is_symlink()) {
            continue;
        }
        if !meta.is_ok_and(|m| m.is_dir()) {
            push_hyg(violations, pkg_rel, 1, "stale-baseline", "LEGACY_INDEXING_ALLOWLIST entry no longer exists; remove it");
            continue;
        }
        let mut needs_allowlist = used_legacy_indexing.contains(pkg_rel);
        if !needs_allowlist {
            for rf in ["src/lib.rs", "src/main.rs"] {
                let rel = format!("{pkg_rel}/{rf}");
                let full = root.join(&rel);
                if let Ok(rmeta) = std::fs::symlink_metadata(&full)
                    && !rmeta.file_type().is_symlink()
                    && !cache.get_mut(root, &rel).is_some_and(|file| has_indexing_slicing_deny(file.prod()))
                {
                    needs_allowlist = true;
                    break;
                }
            }
        }
        if !needs_allowlist {
            push_hyg(
                violations,
                pkg_rel,
                1,
                "stale-baseline",
                "LEGACY_INDEXING_ALLOWLIST entry already denies clippy::indexing_slicing with zero escapes; remove it",
            );
        }
    }
}

/// Every workspace member must inherit `[workspace.lints]` so `unsafe_code = "forbid"` and the
/// panic denies bind it; a crate without `[lints] workspace = true` silently opts out.
fn require_workspace_lints(root: &Path, pkg_rel: &str, violations: &mut Vec<HygieneViolation>) {
    let rel = format!("{pkg_rel}/Cargo.toml");
    let full = root.join(&rel);
    if std::fs::symlink_metadata(&full).is_ok_and(|m| m.file_type().is_symlink()) {
        return push_hyg(violations, rel, 1, "io-error", "symlinked Cargo.toml");
    }
    let src = match std::fs::read_to_string(&full) {
        Ok(src) => src,
        Err(_) => {
            return push_hyg(violations, rel, 1, "io-error", "unreadable Cargo.toml (cannot verify `[lints] workspace = true`)");
        }
    };
    if !parse_toml_entries(&src)
        .iter()
        .any(|e| matches!(e, TomlEntry::Leaf { path, value: TomlVal::Other(v), .. } if *path == ["lints", "workspace"] && v == "true"))
    {
        push_hyg(violations, rel, 1, "lint-policy", "[lints] workspace = true");
    }
}

fn has_indexing_slicing_deny(prod: &str) -> bool {
    let (bytes, mut i) = (prod.as_bytes(), 0usize);
    loop {
        i = skip_ws(bytes, i);
        if bytes.get(i..i + 3) != Some(b"#![") {
            return false;
        }
        let Some(close) = find_matching_delim(bytes, i + 2, b'[', b']') else { return false };
        let compact: String = prod.get(i + 3..close).unwrap_or("").chars().filter(|c| !c.is_whitespace()).collect();
        if ["deny(", "forbid("].iter().any(|kw| {
            compact.strip_prefix(kw).and_then(|r| r.strip_suffix(')')).is_some_and(|l| l.split(',').any(|x| x == "clippy::indexing_slicing"))
        }) {
            return true;
        }
        i = close + 1;
    }
}

fn require_indexing_slicing_deny(root: &Path, rel: &str, cache: &mut WorkspaceRsCache, violations: &mut Vec<HygieneViolation>) {
    let full = root.join(rel);
    if std::fs::symlink_metadata(&full).is_ok_and(|m| m.file_type().is_symlink()) {
        return push_hyg(violations, rel, 1, "io-error", "symlinked source file");
    }
    let Some(file) = cache.get_mut(root, rel) else {
        return push_hyg(violations, rel, 1, "lint-policy", "#![deny(clippy::indexing_slicing)]");
    };
    if !has_indexing_slicing_deny(file.prod()) {
        push_hyg(violations, rel, 1, "lint-policy", "#![deny(clippy::indexing_slicing)]");
    }
}

fn require_doc_test_forbid_unsafe(root: &Path, rel: &str, cache: &mut WorkspaceRsCache, violations: &mut Vec<HygieneViolation>) {
    let full = root.join(rel);
    if std::fs::symlink_metadata(&full).is_ok_and(|m| m.file_type().is_symlink()) {
        return push_hyg(violations, rel, 1, "io-error", "symlinked source file");
    }
    let Some(file) = cache.get_mut(root, rel) else {
        return push_hyg(violations, rel, 1, "lint-policy", "#![doc(test(attr(forbid(unsafe_code))))]");
    };
    let prod = file.prod();
    let (bytes, mut i) = (prod.as_bytes(), 0usize);
    loop {
        i = skip_ws(bytes, i);
        if bytes.get(i..i + 3) != Some(b"#![") {
            break;
        }
        let Some(close) = find_matching_delim(bytes, i + 2, b'[', b']') else { break };
        let compact: String = prod.get(i + 3..close).unwrap_or("").chars().filter(|c| !c.is_whitespace()).collect();
        if compact
            .strip_prefix("doc(test(attr(forbid(")
            .and_then(|r| r.strip_suffix("))))"))
            .is_some_and(|list| list.split(',').any(|item| item == "unsafe_code"))
        {
            return;
        }
        i = close + 1;
    }
    push_hyg(violations, rel, 1, "lint-policy", "#![doc(test(attr(forbid(unsafe_code))))]");
}

fn find_lint_escape<'a>(src: &str, lint: &'a str) -> Option<&'a str> {
    if !src.contains("allow") && !src.contains("expect") {
        return None;
    }
    let compact: String = src.chars().filter(|c| !c.is_whitespace()).collect();
    let bytes = compact.as_bytes();
    for attr in ["allow(", "expect("] {
        let mut s = 0usize;
        while let Some(rel) = compact.get(s..).and_then(|r| r.find(attr)) {
            let (pos, inner_start) = (s + rel, s + rel + attr.len());
            if pos.checked_sub(1).and_then(|k| bytes.get(k)).is_none_or(|&b| !is_ident_byte(b))
                && let Some(close) = compact.get(inner_start..).and_then(|r| r.find(')'))
            {
                for item in compact.get(inner_start..inner_start + close).unwrap_or("").split(',') {
                    if item == lint {
                        return Some(lint.rsplit("::").next().unwrap_or(lint));
                    }
                    if matches!(item, "clippy::restriction" | "clippy::all" | "warnings") {
                        return Some(if item == "warnings" { "warnings" } else { "clippy::" });
                    }
                }
                s = inner_start + close + 1;
            } else {
                s = inner_start;
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;
    #[cfg(unix)]
    use std::path::PathBuf;

    #[cfg(unix)]
    use super::check_integration_test_binaries;
    use super::{check_lint_policy, check_lint_policy_with_baseline, check_lint_policy_with_baselines};
    use crate::scan_util::test_support::TestDir;

    #[cfg(unix)]
    struct ChmodGuard(PathBuf);
    #[cfg(unix)]
    impl Drop for ChmodGuard {
        fn drop(&mut self) {
            let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o755));
        }
    }

    #[test]
    fn too_many_arguments_flags_prod_and_allows_cfg_test() {
        let dir = TestDir::new("lint-policy-too-many-args");
        dir.write("Cargo.toml", "[workspace.lints.rust]\nunsafe_code = \"forbid\"\n[workspace.lints.clippy]\nstring_slice = \"deny\"\n");
        dir.write("crates/demo/Cargo.toml", "[package]\nname = \"demo\"\n[lints]\nworkspace = true\n");
        dir.write(
            "crates/demo/src/lib.rs",
            "#![deny(clippy::indexing_slicing)]\n#[allow(clippy::too_many_arguments)]\npub fn f(a: u8, b: u8, c: u8, d: u8, e: u8, f: u8, g: u8, h: u8) {}\n",
        );
        dir.write(
            "crates/demo/src/ok_test.rs",
            "#[cfg(test)]\nmod t {\n    #[allow(clippy::too_many_arguments)]\n    fn helper(a: u8, b: u8, c: u8, d: u8, e: u8, f: u8, g: u8, h: u8) {}\n}\n",
        );
        let violations = check_lint_policy(dir.path());
        assert!(
            violations
                .iter()
                .any(|v| { v.path == "crates/demo/src/lib.rs" && v.rule == "lint-policy" && v.pattern == "allow(clippy::too_many_arguments)" }),
            "expected prod allow(clippy::too_many_arguments) violation: {violations:?}"
        );
        assert!(
            !violations.iter().any(|v| v.path == "crates/demo/src/ok_test.rs" && v.pattern == "allow(clippy::too_many_arguments)"),
            "cfg(test) allow(clippy::too_many_arguments) must be allowed: {violations:?}"
        );
    }

    #[test]
    fn too_many_arguments_stale_baseline_flags_missing_and_cleaned_files() {
        let dir = TestDir::new("lint-policy-too-many-args-stale");
        dir.write("Cargo.toml", "[workspace.lints.rust]\nunsafe_code = \"forbid\"\n[workspace.lints.clippy]\nstring_slice = \"deny\"\n");
        dir.write("crates/demo/Cargo.toml", "[package]\nname = \"demo\"\n[lints]\nworkspace = true\n");
        dir.write(
            "crates/demo/src/lib.rs",
            "#![doc(test(attr(forbid(unsafe_code))))]\n#![deny(clippy::indexing_slicing)]\n#[allow(clippy::too_many_arguments)]\npub fn f(a: u8, b: u8, c: u8, d: u8, e: u8, f: u8, g: u8, h: u8) {}\n",
        );
        dir.write("crates/demo/src/cleaned.rs", "pub fn ok() {}\n");
        let baseline = &["crates/demo/src/lib.rs", "crates/demo/src/cleaned.rs", "crates/demo/src/deleted.rs"];
        let violations = check_lint_policy_with_baseline(dir.path(), baseline);
        assert!(!violations.iter().any(|v| v.path == "crates/demo/src/lib.rs"), "active baseline entry should not be flagged: {violations:?}");
        assert!(
            violations
                .iter()
                .any(|v| v.path == "crates/demo/src/cleaned.rs" && v.rule == "stale-baseline" && v.pattern.contains("no longer carries")),
            "cleaned file in baseline must be flagged: {violations:?}"
        );
        assert!(
            violations.iter().any(|v| v.path == "crates/demo/src/deleted.rs" && v.rule == "stale-baseline" && v.pattern.contains("no longer exists")),
            "deleted file in baseline must be flagged: {violations:?}"
        );
    }

    #[test]
    fn legacy_indexing_allowlist_flags_missing_and_cleaned_crates_while_keeping_active() {
        let dir = TestDir::new("lint-policy-legacy-indexing-stale");
        dir.write("Cargo.toml", "[workspace.lints.rust]\nunsafe_code = \"forbid\"\n[workspace.lints.clippy]\nstring_slice = \"deny\"\n");
        for pkg in ["crates/active_no_deny", "crates/active_escape", "crates/active_main_no_deny", "crates/cleaned_crate"] {
            dir.write(&format!("{pkg}/Cargo.toml"), "[package]\nname = \"p\"\n[lints]\nworkspace = true\n");
        }
        dir.write("crates/active_no_deny/src/lib.rs", "#![doc(test(attr(forbid(unsafe_code))))]\npub fn f() {}\n");
        dir.write(
            "crates/active_escape/src/lib.rs",
            "#![doc(test(attr(forbid(unsafe_code))))]\n#![deny(clippy::indexing_slicing)]\n#[allow(clippy::indexing_slicing)]\npub fn f(xs: &[u8]) -> u8 { xs[0] }\n",
        );
        dir.write("crates/active_main_no_deny/src/lib.rs", "#![doc(test(attr(forbid(unsafe_code))))]\n#![deny(clippy::indexing_slicing)]\n");
        dir.write("crates/active_main_no_deny/src/main.rs", "fn main() {}\n");
        dir.write(
            "crates/cleaned_crate/src/lib.rs",
            "#![doc(test(attr(forbid(unsafe_code))))]\n#![deny(clippy::indexing_slicing)]\npub fn ok() {}\n#[cfg(test)]\nmod t { #[allow(clippy::indexing_slicing)] fn x(xs: &[u8]) -> u8 { xs[0] } }\n",
        );

        let allowlist =
            &["crates/active_no_deny", "crates/active_escape", "crates/active_main_no_deny", "crates/cleaned_crate", "crates/deleted_crate"];
        let violations = check_lint_policy_with_baselines(dir.path(), &[], allowlist);
        for active in ["crates/active_no_deny", "crates/active_escape", "crates/active_main_no_deny"] {
            assert!(!violations.iter().any(|v| v.path == active), "active allowlist crate {active} must not be flagged: {violations:?}");
        }
        assert!(
            violations.iter().any(|v| v.path == "crates/cleaned_crate" && v.rule == "stale-baseline" && v.pattern.contains("already denies")),
            "cleaned crate in LEGACY_INDEXING_ALLOWLIST must be flagged: {violations:?}"
        );
        assert!(
            violations.iter().any(|v| v.path == "crates/deleted_crate" && v.rule == "stale-baseline" && v.pattern.contains("no longer exists")),
            "missing crate in LEGACY_INDEXING_ALLOWLIST must be flagged: {violations:?}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn unreadable_dirs_emit_io_error_violations_instead_of_passing() {
        let dir = TestDir::new("lint-policy-unreadable-dirs");
        dir.write("Cargo.toml", "[workspace.lints.clippy]\nstring_slice = \"deny\"\n");
        let unreadable_tests = dir.path().join("crates/demo/tests");
        std::fs::create_dir_all(&unreadable_tests).unwrap();
        std::fs::set_permissions(&unreadable_tests, std::fs::Permissions::from_mode(0o000)).unwrap();
        let _guard_tests = ChmodGuard(unreadable_tests.clone());
        if crate::scan_util::read_dir_paths_sorted(&unreadable_tests).is_ok() {
            return; // running as root ignores 0o000 permissions
        }

        let bin_violations = check_integration_test_binaries(dir.path());
        assert!(
            bin_violations.iter().any(|v| v.rule == "io-error" && v.path == "crates/demo/tests"),
            "unreadable tests/ dir must emit io-error violation: {bin_violations:?}"
        );

        let unreadable_apps = dir.path().join("apps");
        std::fs::create_dir_all(&unreadable_apps).unwrap();
        std::fs::set_permissions(&unreadable_apps, std::fs::Permissions::from_mode(0o000)).unwrap();
        let _guard_apps = ChmodGuard(unreadable_apps.clone());

        let policy_violations = check_lint_policy(dir.path());
        assert!(
            policy_violations.iter().any(|v| v.rule == "io-error" && v.path == "apps"),
            "unreadable apps/ dir must emit io-error violation: {policy_violations:?}"
        );
    }

    #[test]
    fn doc_test_forbid_unsafe_rejects_missing_and_deny_only_and_accepts_forbid() {
        let dir = TestDir::new("lint-policy-doc-test-forbid-unsafe");
        dir.write("Cargo.toml", "[workspace.lints.rust]\nunsafe_code = \"forbid\"\n[workspace.lints.clippy]\nstring_slice = \"deny\"\n");
        for pkg in ["crates/missing", "crates/deny_only", "crates/cfg_only", "crates/good", "xtask"] {
            dir.write(&format!("{pkg}/Cargo.toml"), "[package]\nname = \"p\"\n[lints]\nworkspace = true\n");
        }
        dir.write("crates/missing/src/lib.rs", "#![forbid(unsafe_code)]\n#![deny(clippy::indexing_slicing)]\n");
        dir.write(
            "crates/deny_only/src/lib.rs",
            "#![forbid(unsafe_code)]\n#![doc(test(attr(deny(unsafe_code))))]\n#![deny(clippy::indexing_slicing)]\n",
        );
        dir.write(
            "crates/cfg_only/src/lib.rs",
            "#![forbid(unsafe_code)]\n#![cfg_attr(doctest, doc(test(attr(forbid(unsafe_code)))))]\n#![deny(clippy::indexing_slicing)]\n",
        );
        dir.write(
            "crates/good/src/lib.rs",
            "#![forbid(unsafe_code)]\n#![doc(test(attr(forbid(unsafe_code))))]\n#![deny(clippy::indexing_slicing)]\n",
        );
        dir.write("xtask/src/lib.rs", "#![forbid(unsafe_code)]\n#![doc(test(attr(forbid(unsafe_code))))]\n");

        let violations = check_lint_policy(dir.path());
        let doc_test_paths: Vec<&str> = violations
            .iter()
            .filter(|v| v.rule == "lint-policy" && v.pattern == "#![doc(test(attr(forbid(unsafe_code))))]")
            .map(|v| v.path.as_str())
            .collect();
        assert_eq!(
            doc_test_paths,
            ["crates/cfg_only/src/lib.rs", "crates/deny_only/src/lib.rs", "crates/missing/src/lib.rs"],
            "expected missing, deny-only, and cfg-gated crates to fail while unconditional forbid passes: {violations:?}"
        );
    }

    #[test]
    fn require_workspace_lints_fails_closed_on_missing_or_unreadable_cargo_toml() {
        let dir = TestDir::new("lint-policy-missing");
        dir.write("Cargo.toml", "[workspace.lints.rust]\nunsafe_code = \"forbid\"\n[workspace.lints.clippy]\nstring_slice = \"deny\"\n");
        dir.write(
            "crates/no_manifest/src/lib.rs",
            "#![forbid(unsafe_code)]\n#![doc(test(attr(forbid(unsafe_code))))]\n#![deny(clippy::indexing_slicing)]\n",
        );
        let violations = check_lint_policy(dir.path());
        assert!(
            violations.iter().any(|v| v.rule == "io-error" && v.path == "crates/no_manifest/Cargo.toml"),
            "missing member Cargo.toml must fail closed with io-error: {violations:?}"
        );
    }
}
