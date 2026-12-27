//! Ink outlines for the house palettes (`V10.1`): marks filled in a Curvebook colour get a dark ink
//! outline, and lines in its light colours, which are faint on white paper, get a thin ink edge.
//!
//! Runs once over the finished scene so every graph family, legend, and layout panel agrees.

use curvebook_palette::{CURVEBOOK_INK, LineDashStyle, Rgba8, is_house_colour};

use crate::scene::{ChartScene, ScenePrimitive, StrokePaint};

/// Ink visible on each side of an edged line, in points.
const EDGE_PT: f64 = 0.5;

/// Dash lengths scale with stroke width, so an edge would not line up below a dashed line; those get none.
fn edge_for_line(stroke: &StrokePaint, paper: Rgba8) -> Option<StrokePaint> {
    let solid = stroke.dash == LineDashStyle::Solid;
    let faint = solid && stroke.color.a == 255 && is_house_colour(stroke.color) && !stroke.color.meets_wcag_aa_large(paper);
    (faint && stroke.width_pt > 0.0).then_some(StrokePaint { color: CURVEBOOK_INK, width_pt: stroke.width_pt + 2.0 * EDGE_PT, ..*stroke })
}

/// Outline house-coloured marks and edge faint house-coloured lines, leaving user annotations alone.
pub(crate) fn apply_mark_ink(scene: &mut ChartScene) {
    let paper = scene.background.filter(|c| c.a > 0).map_or(Rgba8::WHITE, |c| c.with_alpha(255));
    if !CURVEBOOK_INK.meets_wcag_aa_large(paper) {
        return;
    }
    let mut edges: Vec<(usize, ScenePrimitive)> = Vec::new();
    for (idx, primitive) in scene.primitives.iter_mut().enumerate() {
        let ScenePrimitive::Path { path, fill, stroke: Some(stroke), clip } = primitive else { continue };
        if scene.annotation_spans.iter().any(|span| span.primitives.contains(&idx)) {
            continue;
        }
        match fill {
            Some(fill) if fill.color.with_alpha(255) == stroke.color.with_alpha(255) && is_house_colour(fill.color) => {
                stroke.color = CURVEBOOK_INK.with_alpha(stroke.color.a);
            }
            Some(_) => {}
            None => {
                if let Some(edge) = edge_for_line(stroke, paper) {
                    edges.push((idx, ScenePrimitive::Path { path: path.clone(), fill: None, stroke: Some(edge), clip: *clip }));
                }
            }
        }
    }
    if edges.is_empty() {
        return;
    }

    // Each edge goes directly below its line, so recorded primitive ranges move by the edges before them.
    let shifted = |idx: usize| idx + edges.partition_point(|(at, _)| *at < idx);
    for span in &mut scene.annotation_spans {
        span.primitives = shifted(span.primitives.start)..shifted(span.primitives.end);
    }
    for span in &mut scene.inlay_primitive_spans {
        *span = shifted(span.start)..shifted(span.end);
    }
    for layer in &mut scene.raster_layers {
        layer.primitive_start = shifted(layer.primitive_start);
        layer.primitive_end = shifted(layer.primitive_end);
    }

    let mut with_edges = Vec::with_capacity(scene.primitives.len() + edges.len());
    let mut edges = edges.into_iter().peekable();
    for (idx, primitive) in std::mem::take(&mut scene.primitives).into_iter().enumerate() {
        if let Some((_, edge)) = edges.next_if(|(at, _)| *at == idx) {
            with_edges.push(edge);
        }
        with_edges.push(primitive);
    }
    scene.primitives = with_edges;
}

#[cfg(test)]
mod tests {
    use curvebook_palette::PaletteId;

    use super::*;
    use crate::raster_layer::RasterLayer;
    use crate::scene::{AnnotationPrimitiveSpan, FillPaint, Path2D, PointPt, RectPt};

    fn line(color: Rgba8) -> ScenePrimitive {
        let path = Path2D::line(PointPt::new(0.0, 0.0), PointPt::new(10.0, 10.0));
        ScenePrimitive::Path { path, fill: None, stroke: Some(StrokePaint::solid(color, 1.5)), clip: None }
    }

    fn mark(color: Rgba8) -> ScenePrimitive {
        let path = Path2D::rect(RectPt::new(0.0, 0.0, 5.0, 5.0));
        ScenePrimitive::Path { path, fill: Some(FillPaint::solid(color)), stroke: Some(StrokePaint::solid(color, 1.0)), clip: None }
    }

    fn strokes(scene: &ChartScene) -> Vec<Rgba8> {
        scene.primitives.iter().filter_map(|p| if let ScenePrimitive::Path { stroke: Some(s), .. } = p { Some(s.color) } else { None }).collect()
    }

    fn scene(background: Option<Rgba8>, primitives: Vec<ScenePrimitive>) -> ChartScene {
        let mut scene = ChartScene::new("ink", "Ink", 100.0, 100.0, None);
        scene.background = background;
        scene.primitives = primitives;
        scene
    }

    #[test]
    fn outlines_marks_and_edges_only_faint_house_lines() {
        let indigo = PaletteId::Curvebook.color_at(0);
        let honey = PaletteId::Curvebook.color_at(3);
        let mut s = scene(Some(Rgba8::WHITE), vec![mark(indigo), line(indigo), line(honey), line(honey.with_alpha(120))]);
        apply_mark_ink(&mut s);
        assert_eq!(strokes(&s), [CURVEBOOK_INK, indigo, CURVEBOOK_INK, honey, honey.with_alpha(120)]);
    }

    #[test]
    fn leaves_other_palettes_and_dark_paper_unchanged() {
        let yellow = PaletteId::OkabeIto.color_at(6);
        let honey = PaletteId::Curvebook.color_at(3);
        for (paper, color) in [(Rgba8::WHITE, yellow), (Rgba8::BLACK, honey)] {
            let mut s = scene(Some(paper), vec![mark(color), line(color)]);
            let before = s.primitives.clone();
            apply_mark_ink(&mut s);
            assert_eq!(s.primitives, before);
        }
    }

    #[test]
    fn recorded_ranges_still_cover_the_same_primitives_and_annotations_keep_their_style() {
        let honey = PaletteId::Curvebook.color_at(3);
        let mut s = scene(None, vec![line(honey), line(honey), line(honey), line(honey)]);
        s.raster_layers.push(RasterLayer::new("dense", 1, 3, RectPt::new(0.0, 0.0, 10.0, 10.0), None, 300));
        s.inlay_primitive_spans.push(0..1);
        s.annotation_spans.push(AnnotationPrimitiveSpan { annotation_index: 0, primitives: 3..4 });
        apply_mark_ink(&mut s);
        assert_eq!(strokes(&s), [CURVEBOOK_INK, honey, CURVEBOOK_INK, honey, CURVEBOOK_INK, honey, honey]);
        assert_eq!(s.raster_layers[0].primitive_range(), 2..6);
        assert_eq!(s.inlay_primitive_spans, std::slice::from_ref(&(0..2)));
        assert_eq!(s.annotation_spans[0].primitives, 6..7);
    }
}
