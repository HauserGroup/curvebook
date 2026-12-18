//! Re-exported declarative SVG icon registry, bounded subset parser, `curvebook-render`
//! rasterizer, and pixel-snapped texture cache from [`curvebook_ui_kit::icons`].

pub use curvebook_ui_kit::icons::*;

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::PathBuf;

    use super::*;
    use crate::egui_shell::Tokens;

    #[test]
    fn graph_thumbnails_are_unique_tracked_in_assets_md_and_rasterize_in_all_themes() {
        use crate::dialogs_canvas::GRAPH_TYPE_OPTIONS;
        use crate::theme::UiThemeMode;

        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let repo_root = manifest_dir.parent().and_then(|p| p.parent()).expect("ui-egui lives under crates/ui-egui");
        let assets_md = std::fs::read_to_string(repo_root.join("ASSETS.md")).expect("read ASSETS.md");

        assert_eq!(THUMBNAIL_REGISTRY.len(), GRAPH_TYPE_OPTIONS.len(), "every GRAPH_TYPE_OPTIONS entry must have its own thumbnail");

        let mut seen_kinds = BTreeSet::new();
        let mut seen_names = BTreeSet::new();
        for opt in GRAPH_TYPE_OPTIONS {
            assert!(seen_kinds.insert(opt.thumbnail), "duplicate ThumbnailGlyphKind {:?} for option {}", opt.thumbnail, opt.id);
            let spec = thumbnail_spec(opt.thumbnail);
            assert_eq!(spec.kind, opt.thumbnail, "thumbnail_spec mismatch for {:?}", opt.thumbnail);
            assert!(seen_names.insert(spec.name), "duplicate thumbnail name {}", spec.name);
            assert!(spec.asset_path.starts_with("assets/ui/thumbnails/"));
            assert!(repo_root.join(spec.asset_path).is_file(), "missing thumbnail asset {}", spec.asset_path);
            assert!(assets_md.contains(&format!("`{}`", spec.asset_path)), "{} missing from ASSETS.md", spec.asset_path);

            let parsed = parse_svg_icon(spec.svg).unwrap_or_else(|e| panic!("parse thumbnail {}: {e}", spec.name));
            assert!(!parsed.commands.is_empty(), "thumbnail {} parsed to zero commands", spec.name);

            for mode in UiThemeMode::ALL {
                let tokens = Tokens::for_mode(mode);
                let pal = IconPalette::graph_thumbnail(&tokens);
                for &ppp in &[1.0_f32, 1.5, 2.0] {
                    let px = (32.0 * ppp).round() as u16;
                    let img = rasterize_thumbnail(opt.thumbnail, pal, px, px)
                        .unwrap_or_else(|e| panic!("rasterize thumbnail {} ({mode:?}) at {px}px: {e}", spec.name));
                    assert_eq!(img.resolution(), [usize::from(px), usize::from(px)]);
                    assert!(img.pixels().iter().any(|p| p.a() > 0), "thumbnail {} rendered all-transparent", spec.name);
                }
            }
        }
    }
}
