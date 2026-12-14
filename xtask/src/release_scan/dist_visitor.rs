//! Single-pass combined distribution visitor (`brands` + `cleanroom` + `assets`).

use std::path::Path;

use crate::dist_walker::{DistScanVisitor, format_zip_open_err, walk_dist_tree};
use crate::scan_util::{DistScanStats, ZipOpenError, has_ext_ci, rel_slash, visit_zip_comments, walk_tree_entries};
use crate::zip_read::ZipArchive;

use super::{DiscoveredAsset, ScannedAssetRecord};

#[derive(Default)]
pub(crate) struct CombinedDistConfig<'a> {
    pub run_brands: bool,
    pub run_cleanroom: bool,
    pub brand_display_prefix: Option<&'a str>,
    pub strict_dist_brands: bool,
    pub scan_secrets_text: bool,
}

#[derive(Default)]
pub(crate) struct CombinedDistResult {
    pub stats: DistScanStats,
    pub checked_assets: usize,
    pub brand_hits: Vec<crate::brands::BrandHit>,
    pub cleanroom_hits: Vec<crate::cleanroom::CleanroomHit>,
    pub asset_violations: Vec<String>,
    pub secret_hits: Vec<crate::secrets::SecretHit>,
}

#[derive(Clone, Copy)]
struct CombinedToken {
    brands: bool,
    cleanroom: bool,
    assets: bool,
    secrets_text: bool,
    allow_pkg: bool,
}

struct CombinedDistVisitor<'a> {
    catalog: Option<&'a crate::assets::RepoAssetCatalog>,
    cfg: &'a CombinedDistConfig<'a>,
    res: CombinedDistResult,
}

impl CombinedDistVisitor<'_> {
    fn brand_display(&self, rel: &str) -> String {
        self.cfg.brand_display_prefix.map_or_else(|| rel.to_owned(), |p| format!("{p}/{rel}"))
    }
}

impl DistScanVisitor for CombinedDistVisitor<'_> {
    type FileToken = CombinedToken;

    fn on_file_head(&mut self, rel: &str) -> Option<CombinedToken> {
        let bd = self.brand_display(rel);
        let brands = self.cfg.run_brands && crate::brands::scan_dist_file_head(&bd, rel, self.cfg.strict_dist_brands, &mut self.res.brand_hits);
        let cleanroom = self.cfg.run_cleanroom && !crate::cleanroom::check_dist_forbidden_dir(rel, rel, false, &mut self.res.cleanroom_hits);
        let assets = self.catalog.is_some() && !crate::assets::check_dist_forbidden_dir(rel, rel, &mut self.res.asset_violations);
        let secrets_text = self.cfg.scan_secrets_text && has_ext_ci(Path::new(rel), &["html", "htm", "css", "json", "txt", "xml", "md"]);
        (brands || cleanroom || assets || secrets_text).then_some(CombinedToken { brands, cleanroom, assets, secrets_text, allow_pkg: true })
    }

    fn on_read_error(&mut self, rel: &str, token: &CombinedToken, err: String) -> Result<(), String> {
        if !token.brands && !token.assets && !token.secrets_text {
            crate::cleanroom::push_hit(&mut self.res.cleanroom_hits, rel, 1, "unreadable or oversized file");
            Ok(())
        } else {
            Err(format!("read file `{rel}`: {err}"))
        }
    }

    fn on_top_level_bytes(&mut self, rel: &str, full: &Path, bytes: &[u8], token: &CombinedToken) -> Result<(), String> {
        if token.secrets_text {
            let text = std::str::from_utf8(bytes).map_err(|e| format!("read {}: {e}", full.display()))?;
            crate::secrets::scan_text(rel, text, &mut self.res.secret_hits);
        }
        Ok(())
    }

    fn on_leaf_bytes(
        &mut self,
        display: &str,
        bytes: &[u8],
        _depth: usize,
        is_zip: bool,
        token: &CombinedToken,
    ) -> Result<Option<CombinedToken>, String> {
        if token.brands {
            let bd = self.brand_display(display);
            crate::brands::scan_dist_leaf_bytes(&bd, bytes, is_zip, &mut self.res.brand_hits)?;
        }
        let a_zip = token.assets
            && self.catalog.is_some_and(|c| {
                crate::assets::scan_dist_leaf_bytes(c, display, bytes, &mut self.res.checked_assets, &mut self.res.asset_violations)
            });
        Ok(Some(CombinedToken { assets: a_zip, secrets_text: false, ..*token }))
    }

    fn on_zip_error(
        &mut self,
        display: &str,
        bytes: &[u8],
        token: &CombinedToken,
        zip_token: &Option<CombinedToken>,
        err: ZipOpenError,
    ) -> Result<(), String> {
        if token.brands {
            let bd = self.brand_display(display);
            return Err(format_zip_open_err(&bd, err));
        }
        if token.cleanroom {
            crate::cleanroom::handle_zip_error(display, bytes, token.allow_pkg, &err, &mut self.res.cleanroom_hits);
        }
        if zip_token.is_some_and(|zt| zt.assets) {
            crate::assets::handle_dist_zip_error(display, &err, &mut self.res.asset_violations);
        }
        Ok(())
    }

    fn on_non_zip_bytes(&mut self, display: &str, bytes: &[u8], depth: usize, token: &CombinedToken) -> Result<(), String> {
        if token.cleanroom {
            crate::cleanroom::scan_non_zip_bytes(display, bytes, depth, token.allow_pkg, &mut self.res.cleanroom_hits);
        }
        Ok(())
    }

    fn extra_zip_token(&self, display: &str, token: &CombinedToken, zip_token: &Option<CombinedToken>) -> Option<CombinedToken> {
        (zip_token.is_some_and(|zt| zt.assets) && crate::assets::is_extra_zip_ext(display)).then_some(CombinedToken {
            brands: false,
            cleanroom: false,
            assets: true,
            secrets_text: false,
            allow_pkg: token.allow_pkg,
        })
    }

    fn on_extra_zip_error(&mut self, display: &str, err: ZipOpenError) -> Result<(), String> {
        crate::assets::handle_dist_zip_error(display, &err, &mut self.res.asset_violations);
        Ok(())
    }

    fn on_zip_comments(&mut self, display: &str, zip: &ZipArchive, token: &CombinedToken) {
        if token.brands {
            let bd = self.brand_display(display);
            crate::brands::scan_dist_zip_comments(&bd, zip, &mut self.res.brand_hits);
        }
        if token.cleanroom {
            visit_zip_comments(display, zip, |cp, cm| crate::cleanroom::scan_text_bytes(cp, cm, token.allow_pkg, &mut self.res.cleanroom_hits));
        }
    }

    fn count_archive_entry(&self, token: &CombinedToken) -> bool {
        token.brands || token.cleanroom
    }

    fn on_zip_entry_head(&mut self, entry_display: &str, entry_name: &str, parent_token: &CombinedToken) -> Option<CombinedToken> {
        let be = self.brand_display(entry_display);
        let brands = parent_token.brands && crate::brands::scan_dist_file_head(&be, entry_name, true, &mut self.res.brand_hits);
        let cleanroom =
            parent_token.cleanroom && !crate::cleanroom::check_dist_forbidden_dir(entry_display, entry_name, true, &mut self.res.cleanroom_hits);
        let assets = parent_token.assets && !crate::assets::check_dist_forbidden_dir(entry_name, entry_display, &mut self.res.asset_violations);
        if cleanroom {
            crate::cleanroom::scan_text(
                entry_display,
                entry_name,
                parent_token.allow_pkg,
                &mut self.res.cleanroom_hits,
                &mut std::collections::HashSet::new(),
            );
        }
        (brands || cleanroom || assets).then_some(CombinedToken { brands, cleanroom, assets, secrets_text: false, allow_pkg: parent_token.allow_pkg })
    }
}

pub(crate) fn scan_dist_tree_combined(
    catalog: Option<&crate::assets::RepoAssetCatalog>,
    dist_dir: &Path,
    cfg: &CombinedDistConfig<'_>,
    include_rel: impl Fn(&str) -> bool,
) -> Result<CombinedDistResult, String> {
    let mut visitor = CombinedDistVisitor { catalog, cfg, res: CombinedDistResult::default() };
    visitor.res.stats = walk_dist_tree(dist_dir, include_rel, &mut visitor)?;
    visitor.res.asset_violations.sort();
    visitor.res.asset_violations.dedup();
    Ok(visitor.res)
}

pub(super) fn scan_unpacked_tree(
    asset_catalog: &crate::assets::RepoAssetCatalog,
    item: &DiscoveredAsset,
    stage_dir: &Path,
    violations: &mut Vec<String>,
) -> Result<ScannedAssetRecord, String> {
    scan_tree_symlinks(&item.name, stage_dir, stage_dir, violations)?;
    let cfg = CombinedDistConfig { run_brands: true, run_cleanroom: true, strict_dist_brands: true, ..Default::default() };
    let combined =
        scan_dist_tree_combined(Some(asset_catalog), stage_dir, &cfg, |_| true).map_err(|e| format!("`{}` hygiene scan failed: {e}", item.name))?;
    if combined.stats.files == 0 {
        return Err(format!("`{}` unpacked to zero regular files (failing closed)", item.name));
    }
    violations.extend(combined.brand_hits.into_iter().map(|h| format!("{}!{}:{}: [brands] `{}`", item.name, h.path, h.line, h.brand)));
    violations
        .extend(combined.cleanroom_hits.into_iter().map(|h| format!("{}!{}:{}: [cleanroom] matched `{}`", item.name, h.path, h.line, h.signature)));
    violations.extend(combined.asset_violations.into_iter().map(|v| format!("{}!{v}", item.name)));
    Ok(ScannedAssetRecord {
        name: item.name.clone(),
        kind: item.kind.label(),
        size_bytes: item.size_bytes,
        sha256: item.sha256.clone(),
        unpacked_files: combined.stats.files,
        nested_archive_entries: combined.stats.archive_entries,
        checked_assets: combined.checked_assets,
    })
}

pub(super) fn scan_symlink_entry(asset_name: &str, rel_norm: &str, path: &Path, violations: &mut Vec<String>) -> Result<(), String> {
    let target = std::fs::read_link(path).map_err(|e| format!("read_link `{asset_name}!{rel_norm}`: {e}"))?;
    let src = format!("{asset_name}!{rel_norm}");
    violations.extend(crate::brands::scan_dist_label(&src, rel_norm).into_iter().map(|h| format!("{}:{}: [brands] `{}`", h.path, h.line, h.brand)));
    violations.extend(
        crate::brands::scan_dist_label(&src, &target.to_string_lossy())
            .into_iter()
            .map(|h| format!("{}:{}: [brands] symlink target `{}`", h.path, h.line, h.brand)),
    );
    Ok(())
}

fn scan_tree_symlinks(asset_name: &str, root: &Path, dir: &Path, violations: &mut Vec<String>) -> Result<(), String> {
    walk_tree_entries(dir, &mut |path, meta| {
        if meta.file_type().is_symlink() {
            scan_symlink_entry(asset_name, &rel_slash(root, path)?, path, violations)?;
        }
        Ok(meta.is_dir())
    })
}
