use std::collections::BTreeSet;
use std::path::PathBuf;

use curvebook_chart::{FillRule, LineCap, LineJoin, PathCmd, RectPt};
use egui::{Color32, Context, Rect, Vec2, pos2};
use proptest::prelude::*;

use super::*;
use crate::egui_shell::Tokens;

fn assert_optional_weight_tracked(repo_root: &std::path::Path, assets_md: &str, name: &str, path: &str, embedded: bool) {
    assert!(path.starts_with("assets/ui/icons/"), "{name}: {path} lives outside assets/ui/icons/");
    assert!(repo_root.join(path).is_file(), "{name}: missing asset {path}");
    assert!(assets_md.contains(&format!("`{path}`")), "{path} missing from ASSETS.md");
    assert!(embedded, "{name} has an asset path {path} without embedded SVG");
}

#[test]
fn registry_ids_are_unique_tracked_in_assets_md_and_rasterize_at_all_dpis() {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let repo_root = manifest_dir.parent().and_then(|p| p.parent()).expect("ui-egui lives under crates/ui-egui");
    let assets_md = std::fs::read_to_string(repo_root.join("ASSETS.md")).expect("read ASSETS.md");

    assert_eq!(ICON_REGISTRY.len(), IconId::ALL.len(), "ICON_REGISTRY and IconId::ALL must match 1:1");
    let mut seen_ids = BTreeSet::new();
    let mut seen_names = BTreeSet::new();

    for &id in IconId::ALL {
        let spec = id.spec();
        assert_eq!(spec.id, id, "IconSpec::id mismatch for {}", spec.name);
        assert!(seen_ids.insert(id), "duplicate IconId {id:?}");
        assert!(seen_names.insert(spec.name), "duplicate icon name {}", spec.name);
        assert!(spec.regular_asset_path.starts_with("assets/ui/icons/"));
        assert!(repo_root.join(spec.regular_asset_path).is_file(), "missing asset {}", spec.regular_asset_path);
        assert!(assets_md.contains(&format!("`{}`", spec.regular_asset_path)), "{} missing from ASSETS.md", spec.regular_asset_path);

        let mut weights = vec![IconWeight::Regular];
        for (path, svg, weight) in
            [(spec.fill_asset_path, spec.fill_svg, IconWeight::Fill), (spec.toolbar_asset_path, spec.toolbar_svg, IconWeight::Toolbar)]
        {
            if let Some(path) = path {
                assert_optional_weight_tracked(repo_root, &assets_md, spec.name, path, svg.is_some());
                weights.push(weight);
            }
        }

        for weight in weights {
            let parsed = parse_svg_icon(id.svg_source(weight)).unwrap_or_else(|e| panic!("parse {:?} ({weight:?}): {e}", id));
            assert!(!parsed.commands.is_empty(), "{id:?} ({weight:?}) parsed to zero draw commands");
            for &ppp in &[1.0_f32, 1.5, 2.0] {
                let px = (16.0 * ppp).round() as u16;
                let img = rasterize_icon(id, weight, px, px).unwrap_or_else(|e| panic!("rasterize {id:?} ({weight:?}) at {px}px: {e}"));
                assert_eq!(img.resolution(), [usize::from(px), usize::from(px)]);
                assert!(img.pixels().iter().any(|p| p.a() > 0), "{id:?} ({weight:?}) at {ppp}x rendered all-transparent");
                // Alpha mask invariant: premultiplied white mask has r == g == b == a.
                for p in img.pixels() {
                    assert_eq!([p.r(), p.g(), p.b()], [p.a(), p.a(), p.a()], "alpha mask RGB mismatch for {id:?}");
                }
            }
        }
    }
}

#[test]
fn parser_skips_invisible_bounding_rect_and_handles_svg_subset_primitives() {
    let svg = r#"
    <svg xmlns="http://www.w3.org/2000/svg" viewBox="-10 -20 120 80" fill="none" stroke="currentColor" stroke-width="4" stroke-linecap="square" stroke-linejoin="bevel">
      <title>Subset</title>
      <desc>Exercises every required SVG primitive.</desc>
      <rect x="-10" y="-20" width="120" height="80" fill="none" stroke="none"/>
      <rect x="0" y="0" width="20" height="10" rx="3" ry="5"/>
      <circle cx="40" cy="10" r="8" fill="currentColor" stroke="none"/>
      <ellipse cx="65" cy="10" rx="10" ry="5"/>
      <line x1="0" y1="20" x2="100" y2="20" stroke-linecap="round"/>
      <polyline points="10,30 30,45 50,30" stroke-linejoin="round"/>
      <polygon points="70,30 90,45 75,50" fill="currentColor"/>
      <path d="M5 55 Q15 45 25 55 T45 55"/>
    </svg>"#;

    let parsed = parse_svg_icon(svg).expect("valid SVG subset should parse");
    assert_eq!(parsed.view_box, RectPt { x: -10.0, y: -20.0, width: 120.0, height: 80.0 });
    // Bounding rect skipped -> 7 drawable commands remain.
    assert_eq!(parsed.commands.len(), 7);
    assert!(parsed.commands[0].stroke.is_some());
    assert_eq!(parsed.commands[0].stroke.as_ref().expect("stroke").cap, LineCap::Square);
    assert_eq!(parsed.commands[0].stroke.as_ref().expect("stroke").join, LineJoin::Bevel);
    assert!(parsed.commands[1].fill.is_some() && parsed.commands[1].stroke.is_none());
    assert_eq!(parsed.commands[3].stroke.as_ref().expect("line stroke").cap, LineCap::Round);
    assert!(parsed.commands[3].fill.is_none(), "<line> is never filled");
    assert_eq!(parsed.commands[4].stroke.as_ref().expect("polyline stroke").join, LineJoin::Round);
    assert!(matches!(parsed.commands[5].path.commands.last(), Some(PathCmd::Close)));

    let img = rasterize_svg_icon(&parsed, 48, 32).expect("non-square arbitrary viewBox rasterizes");
    assert_eq!(img.resolution(), [48, 32]);
    assert!(img.pixels().iter().any(|p| p.a() > 0));
}

#[test]
fn svg_icons_upload_once_per_physical_size_snap_to_pixels_and_tint_cleanly() {
    let ctx = Context::default();
    let tint = Tokens::get(&ctx).icon;
    let run_at_dpi = |ppp: f32, size_pt: f32, weight: IconWeight| {
        let mut raw = egui::RawInput::default();
        if let Some(vp) = raw.viewports.get_mut(&egui::ViewportId::ROOT) {
            vp.native_pixels_per_point = Some(ppp);
        }
        let mut painted_rect = Rect::NOTHING;
        let mut out = ctx.run_ui(raw, |ui| {
            // Deliberately offset the allocated rect by fractional logical points to verify V6.7 snapping.
            let min = pos2(12.37, 18.61);
            let rect = Rect::from_min_size(min, Vec2::splat(size_pt));
            painted_rect = snap_icon_rect(ui.ctx(), rect).expect("valid rect").0;
            paint_icon(ui.painter(), rect, IconId::BarChart, weight, tint);
        });
        let px = (size_pt * ppp).round() as u16;
        let uploads: Vec<[usize; 2]> = out
            .textures_delta
            .set
            .iter()
            .filter(|(id, _)| **id != egui::TextureId::Managed(0))
            .flat_map(|(_, deltas)| deltas.iter())
            .map(|d| d.image.resolution())
            .collect();
        out.textures_delta.clear();
        let tex_id = texture_id_for_icon(&ctx, IconId::BarChart, weight, px, px).expect("cached texture");
        let mesh = out
            .shapes
            .iter()
            .find_map(|clipped| match &clipped.shape {
                egui::Shape::Mesh(m) if m.texture_id == tex_id => Some(m),
                _ => None,
            })
            .expect("expected icon mesh");
        // Verify pixel-snapped origin and exact 1:1 physical dimensions (V6.7).
        let min_px_x = painted_rect.min.x * ppp;
        let min_px_y = painted_rect.min.y * ppp;
        assert!((min_px_x - min_px_x.round()).abs() < 1e-4, "unsnapped x origin at {ppp}x: {min_px_x}");
        assert!((min_px_y - min_px_y.round()).abs() < 1e-4, "unsnapped y origin at {ppp}x: {min_px_y}");
        assert!((painted_rect.width() * ppp - f32::from(px)).abs() < 1e-4);
        assert!((painted_rect.height() * ppp - f32::from(px)).abs() < 1e-4);
        // Verify single-token tint applied uniformly across mesh vertices.
        assert!(mesh.vertices.iter().all(|v| v.color == tint), "vertex color must equal single token tint");
        (uploads, [usize::from(px), usize::from(px)])
    };

    for &(ppp, size_pt, weight) in &[(1.0_f32, 16.0_f32, IconWeight::Regular), (1.5, 16.0, IconWeight::Regular), (2.0, 20.0, IconWeight::Fill)] {
        let (u1, expected) = run_at_dpi(ppp, size_pt, weight);
        assert_eq!(u1, vec![expected], "first frame at {ppp}x should upload once");
        let (u2, _) = run_at_dpi(ppp, size_pt, weight);
        assert!(u2.is_empty(), "second frame at {ppp}x should reuse cached texture");
    }
}

#[test]
fn hostile_and_malformed_svgs_return_typed_errors() {
    assert_eq!(parse_svg_icon(""), Err(SvgIconError::EmptyInput));
    assert_eq!(parse_svg_icon("   \n\t "), Err(SvgIconError::EmptyInput));

    let huge = format!("<svg viewBox=\"0 0 256 256\">{}</svg>", " ".repeat(MAX_SVG_BYTES + 1));
    assert!(matches!(parse_svg_icon(&huge), Err(SvgIconError::InputTooLarge { .. })));

    assert!(matches!(parse_svg_icon("<g/>"), Err(SvgIconError::MissingRootSvg)));
    assert!(matches!(parse_svg_icon("<svg/>"), Err(SvgIconError::InvalidViewBox { .. })));
    assert!(matches!(parse_svg_icon(r#"<svg viewBox="0 0 -10 10"/>"#), Err(SvgIconError::InvalidViewBox { .. })));
    assert!(matches!(parse_svg_icon(r#"<svg viewBox="0 0 10 10"><circle r="-1"/></svg>"#), Err(SvgIconError::NegativeDimension { .. })));
    assert!(matches!(parse_svg_icon(r#"<svg viewBox="0 0 10 10"><path d="L 1 2"/></svg>"#), Err(SvgIconError::InvalidPathData { .. })));
    assert!(matches!(parse_svg_icon(r#"<svg viewBox="0 0 10 10"><polyline points="1 2 3"/></svg>"#), Err(SvgIconError::InvalidPoints { .. })));
    assert!(matches!(parse_svg_icon(r#"<svg viewBox="0 0 10 10"><line stroke-linecap="wat"/></svg>"#), Err(SvgIconError::InvalidLineCap { .. })));
    assert!(matches!(parse_svg_icon(r#"<svg viewBox="0 0 10 10"><path d="M0 0 L1e300 0"/></svg>"#), Err(SvgIconError::NonFiniteGeometry)));
    assert!(matches!(parse_svg_icon(r#"<!DOCTYPE svg><svg viewBox="0 0 10 10"/>"#), Err(SvgIconError::XmlSyntax { .. })));

    let deep = format!("<svg viewBox=\"0 0 10 10\">{}{}</svg>", "<g>".repeat(MAX_SVG_DEPTH + 2), "</g>".repeat(MAX_SVG_DEPTH + 2));
    assert!(matches!(parse_svg_icon(&deep), Err(SvgIconError::TooDeep { .. })));

    let tiny_vb_huge_stroke =
        parse_svg_icon(r#"<svg viewBox="0 0 0.001 0.001"><line x1="0" y1="0" x2="1" y2="1" stroke="currentColor" stroke-width="100000"/></svg>"#)
            .expect("parses within SVG coord bounds");
    assert!(matches!(rasterize_svg_icon(&tiny_vb_huge_stroke, 32, 32), Err(SvgIconError::StrokeTooWideForTarget { .. })));
    assert!(matches!(rasterize_svg_icon(&tiny_vb_huge_stroke, 0, 16), Err(SvgIconError::InvalidPixelSize { .. })));
}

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

#[test]
fn parser_resolves_semantic_paint_slots_and_stroke_dasharray() {
    let svg = r#"
    <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64">
      <line x1="4" y1="32" x2="60" y2="32" stroke="var(--cb-muted, #888)" stroke-width="4" stroke-dasharray="6 4"/>
      <circle cx="20" cy="24" r="8" fill="var(--cb-primary, #0072B2)"/>
      <circle cx="44" cy="40" r="8" fill="var(--cb-secondary, #D55E00)"/>
    </svg>"#;
    let parsed = parse_svg_icon(svg).expect("multi-slot SVG parses");
    assert_eq!(parsed.commands.len(), 3);
    let st = parsed.commands[0].stroke.as_ref().expect("dashed line stroke");
    assert_eq!(st.slot, PaintSlot::Muted);
    assert_eq!(st.dash_pattern, vec![6.0, 4.0]);
    assert_eq!(parsed.commands[1].fill.expect("primary circle").slot, PaintSlot::Primary);
    assert_eq!(parsed.commands[2].fill.expect("secondary circle").slot, PaintSlot::Secondary);

    let pal = IconPalette::from_colors(Color32::from_rgb(0, 114, 178), Color32::from_rgb(213, 94, 0), Color32::from_rgb(130, 140, 150));
    let img = rasterize_svg_icon_colored(&parsed, pal, 64, 64).expect("colored rasterization");
    assert!(img.pixels().iter().any(|p| p.b() > p.r() && p.a() > 200), "expected blue-dominant primary pixel");
    assert!(img.pixels().iter().any(|p| p.r() > p.b() && p.a() > 200), "expected orange-dominant secondary pixel");

    // Unknown CSS custom property and negative dash lengths are rejected cleanly.
    assert!(parse_svg_icon(r#"<svg viewBox="0 0 10 10"><rect width="5" height="5" fill="var(--unknown)"/></svg>"#).is_err());
    assert!(
        parse_svg_icon(r#"<svg viewBox="0 0 10 10"><line x1="0" y1="0" x2="5" y2="5" stroke="currentColor" stroke-dasharray="-2 4"/></svg>"#)
            .is_err()
    );
}

#[test]
fn graph_sheet_icon_maps_each_plot_family() {
    use curvebook_doc::{ColumnDesignHint, ColumnTable, DataSheet, DiagnosticPlotKind, GraphKind, GraphSheet, TableArchetype};

    let col = ColumnTable::new(ColumnDesignHint::default(), 2, 3).expect("create column table");
    let ds = DataSheet::new("data-1", "Data", TableArchetype::Column(col)).expect("create data sheet");
    let make_gs = |kind: GraphKind| {
        let mut gs = GraphSheet::new_uninitialized_for_data("g-test", &ds).expect("create graph sheet");
        gs.spec.kind = kind;
        gs
    };

    assert_eq!(graph_sheet_icon(&make_gs(GraphKind::Survival)), IconId::SurvivalSteps);
    assert_eq!(graph_sheet_icon(&make_gs(GraphKind::PartsOfWhole)), IconId::ChartDonut);
    assert_eq!(graph_sheet_icon(&make_gs(GraphKind::Histogram)), IconId::Histogram);
    assert_eq!(graph_sheet_icon(&make_gs(GraphKind::Grouped)), IconId::BarChart);
    assert_eq!(graph_sheet_icon(&make_gs(GraphKind::Diagnostic(DiagnosticPlotKind::Heatmap))), IconId::HeatmapGrid);
    assert_eq!(graph_sheet_icon(&make_gs(GraphKind::Diagnostic(DiagnosticPlotKind::RocCurve))), IconId::DiagnosticPlot);
    assert_eq!(graph_sheet_icon(&make_gs(GraphKind::Diagnostic(DiagnosticPlotKind::ForestPlot))), IconId::BoxWhisker);
    assert_eq!(graph_sheet_icon(&make_gs(GraphKind::Diagnostic(DiagnosticPlotKind::Volcano))), IconId::ScatterDots);
}

#[test]
fn parser_converts_elliptical_arcs_to_cubic_beziers_and_honors_even_odd_fill_rule() {
    // Compact SVG flags (`01` without spaces) plus rotated elliptical arc and even-odd donut hole.
    let svg = r#"
    <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32">
      <path fill="currentColor" fill-rule="evenodd" d="M16 2A14 14 0 1 1 15.99 2ZM16 10a6 6 30 010 12a6 6 30 010-12Z"/>
    </svg>"#;
    let parsed = parse_svg_icon(svg).expect("arc + evenodd SVG should parse");
    assert_eq!(parsed.commands.len(), 1);
    assert_eq!(parsed.commands[0].fill.expect("fill").rule, FillRule::EvenOdd);
    assert!(parsed.commands[0].path.commands.iter().any(|c| matches!(c, PathCmd::CubicTo { .. })));

    let img = rasterize_svg_icon(&parsed, 32, 32).expect("rasterize arc donut");
    // Ring pixel at (16, 5) is filled; center hole pixel at (16, 16) stays transparent under evenodd.
    let ring = img.pixels().get(5 * 32 + 16).copied().unwrap_or_default();
    let hole = img.pixels().get(16 * 32 + 16).copied().unwrap_or_default();
    assert!(ring.a() > 200, "expected opaque ring pixel, got alpha={}", ring.a());
    assert_eq!(hole.a(), 0, "expected transparent center hole under evenodd, got alpha={}", hole.a());
}

#[test]
fn toolbar_glyphs_are_single_opaque_primary_silhouettes() {
    // The squint rule (`docs/design-language.md` §8): a toolbar glyph is one full-strength
    // silhouette, so it may paint only the Primary slot at full opacity — no translucent
    // second tone, secondary accent, or muted outline.
    for &id in IconId::ALL.iter().filter(|id| id.has_toolbar()) {
        let parsed = parse_svg_icon(id.svg_source(IconWeight::Toolbar)).unwrap_or_else(|e| panic!("parse {id:?} toolbar glyph: {e}"));
        for cmd in &parsed.commands {
            let fill = cmd.fill.map(|f| (f.slot, f.alpha));
            let stroke = cmd.stroke.as_ref().map(|s| (s.slot, s.alpha));
            for (slot, alpha) in fill.into_iter().chain(stroke) {
                assert_eq!(slot, PaintSlot::Primary, "{id:?} toolbar glyph paints a non-primary slot");
                assert!((alpha - 1.0).abs() < f32::EPSILON, "{id:?} toolbar glyph has a translucent layer ({alpha})");
            }
        }
    }

    // Disabled glyphs keep their landmark ink, faded (not greyed); enabled ones paint it at full strength.
    let tokens = Tokens::for_mode(crate::theme::UiThemeMode::Light);
    let on = IconPalette::toolbar_solid(&tokens, ToolbarIconInk::Purple, true, false);
    let off = IconPalette::toolbar_solid(&tokens, ToolbarIconInk::Purple, false, false);
    assert_eq!(on.primary, tokens.icon_ink_purple.to_array());
    assert_eq!(off.primary, tokens.icon_ink_purple.gamma_multiply(TOOLBAR_DISABLED_ALPHA).to_array());
    assert!(on.primary == on.secondary && on.secondary == on.muted, "toolbar palette must be single-colour");

    // Dark and HighContrast lift disabled alpha so dimmed icons remain distinguishable on dark/black chrome.
    let dark_tokens = Tokens::for_mode(crate::theme::UiThemeMode::Dark);
    let dark_off = IconPalette::toolbar_solid(&dark_tokens, ToolbarIconInk::Neutral, false, false);
    assert_eq!(dark_off.primary, dark_tokens.icon_ink_neutral.gamma_multiply(toolbar_disabled_alpha(crate::theme::UiThemeMode::Dark)).to_array());
    assert!(dark_off.primary[3] > off.primary[3], "Dark disabled alpha must exceed Light disabled alpha");
    let hc_tokens = Tokens::for_mode(crate::theme::UiThemeMode::HighContrast);
    let hc_off = IconPalette::toolbar_solid(&hc_tokens, ToolbarIconInk::Neutral, false, false);
    assert_eq!(hc_off.primary, hc_tokens.icon_ink_neutral.gamma_multiply(toolbar_disabled_alpha(crate::theme::UiThemeMode::HighContrast)).to_array());
    assert!(hc_off.primary[3] > dark_off.primary[3], "HighContrast disabled alpha must exceed Dark disabled alpha");
}

#[test]
fn v8_7_fill_variants_are_distinct_and_cover_toggleable_icons() {
    // V8.7 (`docs/design-language.md`): filled `fill=1` variants are reserved for selected/open
    // states and must never silently alias their `fill=0` regular SVG (e.g. upstream
    // `content_paste.svg == content_paste-fill.svg`).
    for &id in IconId::ALL {
        let spec = id.spec();
        if let Some(fill_svg) = spec.fill_svg {
            let fill_path = spec.fill_asset_path.expect("fill_svg must carry fill_asset_path");
            assert_ne!(fill_path, spec.regular_asset_path, "{id:?}: fill_asset_path aliases regular_asset_path");
            assert_ne!(fill_svg.trim(), spec.regular_svg.trim(), "{id:?}: fill SVG is byte-identical to regular SVG ({fill_path})");
            for px in [16_u16, 24_u16] {
                let reg_img = rasterize_icon(id, IconWeight::Regular, px, px).expect("rasterize regular");
                let fill_img = rasterize_icon(id, IconWeight::Fill, px, px).expect("rasterize fill");
                assert_ne!(reg_img.pixels(), fill_img.pixels(), "{id:?}: fill=1 raster matches fill=0 at {px}px");
            }
        }
    }

    // Every toggleable/selectable icon across toolbar toggles, Navigator rows, Inspector tabs,
    // floating-note actions, and status chips must carry a distinct `fill=1` variant.
    let required_v8_7_toggles = [
        IconId::SidebarSimple,
        IconId::SidebarRight,
        IconId::SquareSplitHorizontal,
        IconId::TreeStructure,
        IconId::Folder,
        IconId::FolderOpen,
        IconId::House,
        IconId::Ruler,
        IconId::Snowflake,
        IconId::PushPin,
        IconId::Funnel,
        IconId::Crosshair,
        IconId::SquaresFour,
        IconId::GitFork,
        IconId::Table,
        IconId::InfoCircleDoc,
        IconId::LayoutMosaic,
        IconId::ScatterCurve,
        IconId::Sigma,
        IconId::BarChart,
        IconId::BoxWhisker,
        IconId::ChartDonut,
        IconId::HeatmapGrid,
        IconId::PcaBiplot,
        IconId::PlateMap,
        IconId::Palette,
        IconId::Eye,
        IconId::PencilSimple,
        IconId::CheckCircle,
        IconId::InfoCircle,
        IconId::WarningTriangle,
        IconId::XCircle,
    ];
    for id in required_v8_7_toggles {
        assert!(id.has_fill(), "{id:?} is a V8.7 toggle/selection icon and must expose a distinct fill=1 variant");
    }
    // Upstream `content_paste.svg == content_paste-fill.svg`; clipboard paste must not claim a fake fill.
    assert!(!IconId::ClipboardText.has_fill(), "ClipboardText must not register an identical fill=1 SVG");
}

#[test]
fn unified_icon_family_retires_phosphor_base_and_solid_duplicates() {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let repo_root = manifest_dir.parent().and_then(|p| p.parent()).expect("ui-egui lives under crates/ui-egui");
    let icons_root = repo_root.join("assets/ui/icons");

    assert!(!icons_root.join("base").exists(), "Phosphor directory assets/ui/icons/base/ must be completely retired");

    let mut referenced = BTreeSet::new();
    for spec in ICON_REGISTRY {
        assert!(!spec.regular_asset_path.contains("/base/"), "{} still points into retired base/", spec.name);
        assert!(!spec.regular_asset_path.ends_with("_solid.svg"), "{} still points to retired *_solid.svg", spec.name);
        assert!(!spec.regular_asset_path.contains("opsz20"), "{} uses forbidden opsz=20 asset", spec.name);
        referenced.insert(spec.regular_asset_path.to_owned());

        if let Some(fill_path) = spec.fill_asset_path {
            assert!(!fill_path.contains("/base/"), "{} fill still points into retired base/", spec.name);
            assert!(!fill_path.contains("opsz20"), "{} fill uses forbidden opsz=20 asset", spec.name);
            referenced.insert(fill_path.to_owned());
        }
        if let Some(tb_path) = spec.toolbar_asset_path {
            assert_eq!(
                tb_path, spec.regular_asset_path,
                "{}: toolbar_asset_path must share the unified fill=0 family with regular_asset_path",
                spec.name
            );
            referenced.insert(tb_path.to_owned());
        }
    }

    // Verify zero orphaned SVGs, zero `*_solid.svg`, and zero `opsz20` files remain under `assets/ui/icons/`.
    let mut stack = vec![icons_root];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).expect("read icons dir") {
            let path = entry.expect("dir entry").path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().and_then(|e| e.to_str()) == Some("svg") {
                let rel = path.strip_prefix(repo_root).expect("relative to repo root").to_string_lossy().replace('\\', "/");
                assert!(!rel.ends_with("_solid.svg"), "retired solid duplicate remains on disk: {rel}");
                assert!(!rel.contains("opsz20"), "forbidden opsz20 SVG remains on disk: {rel}");
                assert!(referenced.contains(&rel), "unreferenced SVG on disk under assets/ui/icons/: {rel}");
            }
        }
    }
}

proptest! {
    #[test]
    fn hostile_arbitrary_svg_strings_never_panic(raw in ".*") {
        let res = parse_svg_icon(&raw);
        if let Ok(parsed) = res {
            let _ = rasterize_svg_icon(&parsed, 16, 16);
        }
    }

    #[test]
    fn hostile_attribute_fuzzing_never_panics(
        vb in "[0-9a-zA-Z., \\-]{0,40}",
        d in "[MmLlHhVvCcSsQqTtAaZz0-9., \\-eE+]{0,80}",
        pts in "[0-9., \\-a-z]{0,60}",
        sw in "[0-9.\\-a-z]{0,16}",
        rx in "[0-9.\\-a-z]{0,16}",
    ) {
        let svg = format!(
            r#"<svg viewBox="{vb}"><path d="{d}" stroke="currentColor" stroke-width="{sw}"/><rect x="0" y="0" width="20" height="20" rx="{rx}"/><polyline points="{pts}"/></svg>"#
        );
        if let Ok(parsed) = parse_svg_icon(&svg) {
            let _ = rasterize_svg_icon(&parsed, 24, 24);
        }
    }
}
