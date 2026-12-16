//! Publication-quality SVG figure and multi-panel layout export for CurveBook.
//!
//! Layer L3 crate. Governing spec: `docs/implementation/graphing-and-layouts.md` (§6) and `docs/file-formats.md`.
#![forbid(unsafe_code)]
#![doc(test(attr(forbid(unsafe_code))))]
#![deny(clippy::indexing_slicing)]

pub mod writer;

pub use writer::{
    MAX_SVG_OUTPUT_BYTES, MAX_SVG_PATH_COMMANDS, MAX_SVG_PRIMITIVES, SvgError, SvgExportOptions, fmt_compact_f64, has_embeddable_bundled_fonts,
    render_svg, render_svg_with_typography, sanitize_svg_id, svg_embed_fonts_warning_for_faces, unique_group_id, validate_svg_structure,
};

/// Default SVG XML namespace URI.
pub const SVG_XMLNS: &str = "http://www.w3.org/2000/svg";

#[cfg(test)]
mod tests {
    use curvebook_chart::{ChartScene, Path2D, PointPt, ScenePrimitive, StrokePaint};
    use curvebook_palette::Rgba8;

    use super::{SVG_XMLNS, SvgExportOptions, render_svg, validate_svg_structure};

    #[test]
    fn svg_namespace_is_standard() {
        assert!(SVG_XMLNS.starts_with("http://"));
    }

    #[test]
    fn render_and_validate_svg_roundtrip() {
        let mut scene = ChartScene::new("graph-1", "Dose Response", 240.0, 180.0, Some(Rgba8::WHITE));
        scene.primitives.push(ScenePrimitive::Path {
            path: Path2D::line(PointPt::new(10.0, 10.0), PointPt::new(100.0, 90.0)),
            fill: None,
            stroke: Some(StrokePaint::solid(Rgba8::BLACK, 1.0)),
            clip: None,
        });
        let svg = render_svg(&scene, &SvgExportOptions::default()).expect("render svg");
        validate_svg_structure(&svg).expect("valid svg");
        assert!(svg.contains("<path"));
    }
}
